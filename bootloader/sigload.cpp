#include <intrin.h>
#include <string.h>
#include <wchar.h>
#include "sigload.h"
#include <efiser.h>
#include "sigcheck.h"
#include "misc.h"
#include "quibble.h"
#include "print.h"

// Made by bootloader/build.sh from the certificates in bootloader/keys and the driver's own.
extern const sig_cert sig_roots[];
extern const size_t sig_root_count;

static const wchar_t catalog_path[] = L"CatRoot\\{F750E6C3-38EE-11D1-85E5-00C04FC295EE}";
static const size_t max_kept = 16;

struct catalog {
    uint8_t* data;
    size_t size;
};

static bool active, started;
static sig_trust* trust;
static EFI_FILE_HANDLE system_dir, catalog_dir;
static catalog kept[max_kept]; // catalogs that vouched for a program, to try first for the next one
static size_t kept_count;
static catalog scanned;
static const wchar_t* current_name = L"?";
static uint64_t ticks, ticks_per_ms;
static unsigned checked, by_catalog;

extern "C" void* sig_calloc(size_t count, size_t size) {
    void* p;

    if (size && count > SIZE_MAX / size)
        return nullptr;
    if (EFI_ERROR(systable->BootServices->AllocatePool(EfiLoaderData, count * size, &p)))
        return nullptr;
    memset(p, 0, count * size);
    return p;
}

extern "C" void sig_free(void* p) {
    if (p)
        systable->BootServices->FreePool(p);
}

extern "C" int sig_no_snprintf(char*, size_t, const char*, ...) {
    return -1;
}

// QEMU saves this line for the tests. A computer without a serial port has nowhere to send it.
static void serial(const char* line) {
    EFI_GUID guid = EFI_SERIAL_IO_PROTOCOL_GUID;
    EFI_SERIAL_IO_PROTOCOL* port;
    UINTN size = strlen(line);

    if (!EFI_ERROR(systable->BootServices->LocateProtocol(&guid, nullptr, (void**)&port)))
        port->Write(port, &size, (void*)line);
}

bool sig_secure_boot() {
    EFI_GUID guid = EFI_GLOBAL_VARIABLE;
    uint8_t on = 0, setup = 0;
    UINTN size = sizeof(on);

    if (EFI_ERROR(systable->RuntimeServices->GetVariable((CHAR16*)L"SecureBoot", &guid, nullptr, &size, &on)))
        return false;
    size = sizeof(setup);
    // In setup mode the firmware accepts any loader, so Secure Boot protects nothing yet.
    if (EFI_ERROR(systable->RuntimeServices->GetVariable((CHAR16*)L"SetupMode", &guid, nullptr, &size, &setup)))
        setup = 0;
    return on == 1 && setup == 0;
}

void sig_filter_options(char* options) {
    // Each of these makes Windows accept code that nobody signed, or hands it to a debugger.
    static const char* const refused[] = {"TESTSIGNING", "NOINTEGRITYCHECKS", "DISABLE_INTEGRITY_CHECKS", "DEBUG"};

    if (!options || !sig_secure_boot())
        return;

    for (char* s = options; *s;) {
        char* end = s;
        while (*end && *end != ' ')
            end++;

        const char* word = *s == '/' ? s + 1 : s;
        for (const char* name : refused) {
            size_t len = strlen(name);

            if ((size_t)(end - word) >= len && !strnicmp(word, name, len)) {
                print_string("Secure Boot is on: the option ");
                print_string(std::string_view(s, end - s));
                print_string(" is ignored.\n");
                serial("LOADER-SIGNATURES ignored ");
                serial(name);
                serial("\r\n");
                memset(s, ' ', end - s);
                break;
            }
        }
        s = *end ? end + 1 : end;
    }
}

static void drop(catalog& c) {
    sig_free(c.data);
    c = {};
}

// Catalogs belong to one Windows. The menu can start another one after a refusal.
static void forget_catalogs() {
    for (size_t i = 0; i < kept_count; i++)
        drop(kept[i]);
    kept_count = 0;
    if (catalog_dir)
        catalog_dir->Close(catalog_dir);
    catalog_dir = nullptr;
}

void sig_start(EFI_FILE_HANDLE system32, bool forced) {
    forget_catalogs();
    started = true;
    active = false;
    if (!forced && !sig_secure_boot())
        return;

    if (!trust)
        trust = sig_trust_new(sig_roots, sig_root_count);
    system_dir = system32;
    checked = by_catalog = 0;
    ticks = 0;

    uint64_t before = __rdtsc();
    systable->BootServices->Stall(10000);
    ticks_per_ms = (__rdtsc() - before) / 10;
    // Without the certificates nothing can pass, and that is the safe way to fail.
    active = true;
}

void sig_name(const wchar_t* name) {
    current_name = name;
}

static bool is_catalog(const EFI_FILE_INFO* info) {
    size_t len = wcslen((const wchar_t*)info->FileName);

    return !(info->Attribute & EFI_FILE_DIRECTORY) && len > 4 &&
           !wcsicmp((const wchar_t*)info->FileName + len - 4, L".cat");
}

// Reads one catalog into scanned. The btrfs reader gives no file size in a folder listing, so ask the file.
static bool read_catalog(const wchar_t* name) {
    EFI_GUID guid = EFI_FILE_INFO_ID;
    wchar_t buf[1024];
    UINTN len = sizeof(buf);
    auto info = (EFI_FILE_INFO*)buf;
    EFI_FILE_HANDLE file;
    bool ok = false;

    if (EFI_ERROR(catalog_dir->Open(catalog_dir, &file, (CHAR16*)name, EFI_FILE_MODE_READ, 0)))
        return false;
    if (!EFI_ERROR(file->GetInfo(file, &guid, &len, info)) && info->FileSize > 0 &&
        info->FileSize < 64 * 1024 * 1024) {
        len = info->FileSize;
        scanned.data = (uint8_t*)sig_calloc(1, len);
        scanned.size = len;
        ok = scanned.data && !EFI_ERROR(file->Read(file, &len, scanned.data)) && len == scanned.size;
    }
    file->Close(file);
    if (!ok)
        drop(scanned);
    return ok;
}

// Catalogs that were useful before come first, then the whole folder, one file in memory at a time.
static bool get_catalog(void*, size_t index, const uint8_t** data, size_t* size) {
    if (index < kept_count) {
        *data = kept[index].data;
        *size = kept[index].size;
        return true;
    }

    if (index == kept_count) {
        if (!system_dir)
            return false;
        if (!catalog_dir && EFI_ERROR(open_file(system_dir, &catalog_dir, catalog_path))) {
            catalog_dir = nullptr;
            return false;
        }
        if (EFI_ERROR(catalog_dir->SetPosition(catalog_dir, 0)))
            return false;
    }

    drop(scanned);
    while (true) {
        wchar_t buf[1024];
        UINTN len = sizeof(buf);
        auto info = (EFI_FILE_INFO*)buf;

        if (EFI_ERROR(catalog_dir->Read(catalog_dir, &len, buf)) || len == 0)
            return false;
        if (is_catalog(info) && read_catalog((const wchar_t*)info->FileName)) {
            *data = scanned.data;
            *size = scanned.size;
            return true;
        }
    }
}

EFI_STATUS sig_check_file(const uint8_t* data, size_t size) {
    // A program loaded before the folder is known is still checked, without catalogs.
    if (!started)
        sig_start(nullptr, false);
    if (!active)
        return EFI_SUCCESS;

    sig_catalogs catalogs = {get_catalog, nullptr};
    uint64_t before = __rdtsc();
    int used = -1;
    sig_result result = trust ? sig_check(trust, data, size, &catalogs, &used) : sig_result::untrusted;

    if (used >= 0) {
        by_catalog++;
        if ((size_t)used >= kept_count && kept_count < max_kept) {
            kept[kept_count++] = scanned;
            scanned = {};
        }
    }
    drop(scanned);
    ticks += __rdtsc() - before;
    checked++;

    if (result == sig_result::ok)
        return EFI_SUCCESS;

    char s[512], *p;
    p = stpcpy(s, "LOADER-SIGNATURES refused ");
    p = stpcpy_utf16(p, current_name);
    p = stpcpy(p, ": ");
    p = stpcpy(p, sig_reason(result));
    p = stpcpy(p, "\r\n");
    serial(s);

    p = stpcpy(s, "\nWindows will not start. ");
    p = stpcpy_utf16(p, current_name);
    p = stpcpy(p, " failed the signature check:\n");
    p = stpcpy(p, sig_reason(result));
    p = stpcpy(p, ".\nRestart and pick a snapshot in the menu, or put the original file back.\n\n");
    print_string(s);
    return EFI_SECURITY_VIOLATION;
}

void sig_report() {
    if (!active)
        return;

    char s[160], *p;
    p = stpcpy(s, "LOADER-SIGNATURES checked=");
    p = dec_to_str(p, checked);
    p = stpcpy(p, " catalog=");
    p = dec_to_str(p, by_catalog);
    p = stpcpy(p, " ms=");
    p = dec_to_str(p, ticks_per_ms ? ticks / ticks_per_ms : 0);
    p = stpcpy(p, "\r\n");
    serial(s);

    p = stpcpy(s, "Signatures checked: ");
    p = dec_to_str(p, checked);
    p = stpcpy(p, " programs in ");
    p = dec_to_str(p, ticks_per_ms ? ticks / ticks_per_ms : 0);
    p = stpcpy(p, " ms.\n");
    print_string(s);

    // The check stays on: a program loaded after this point is still checked, without catalogs.
    forget_catalogs();
    system_dir = nullptr;
}
