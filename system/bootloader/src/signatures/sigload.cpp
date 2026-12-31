#include <intrin.h>
#include <string.h>
#include <wchar.h>
#include "sigload.h"
#include <efiser.h>
#include "sigcheck.h"
#include "misc.h"
#include "quibble.h"
#include "menu/print.h"

// Made by system/bootloader/build.sh from the certificates in system/bootloader/src/signatures/keys and the driver's own.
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
void sig_serial(const char* line) {
    EFI_GUID guid = EFI_SERIAL_IO_PROTOCOL_GUID;
    EFI_SERIAL_IO_PROTOCOL* port;
    UINTN size = strlen(line);

    if (!EFI_ERROR(systable->BootServices->LocateProtocol(&guid, nullptr, (void**)&port)))
        port->Write(port, &size, (void*)line);
}

static bool read_flag(const wchar_t* name, uint8_t* value) {
    EFI_GUID guid = EFI_GLOBAL_VARIABLE;
    UINTN size = sizeof(*value);

    return !EFI_ERROR(systable->RuntimeServices->GetVariable((CHAR16*)name, &guid, nullptr, &size, value));
}

bool sig_secure_boot() {
    uint8_t on = 0, setup = 0;

    if (!read_flag(L"SecureBoot", &on))
        return false;
    // In setup mode the firmware accepts any loader, so Secure Boot protects nothing yet.
    if (!read_flag(L"SetupMode", &setup))
        setup = 0;
    return on == 1 && setup == 0;
}

bool sig_has_secure_boot() {
    uint8_t value;

    return read_flag(L"SecureBoot", &value) && read_flag(L"SetupMode", &value);
}

static void say_dropped(void*, const char* word, size_t len) {
    // The word comes from a file anyone can write, so show a bounded part of it.
    char shown[61] = {};

    memcpy(shown, word, len < 60 ? len : 60);
    print_string("Secure Boot is on: the option ");
    print_string(shown);
    print_string(" is ignored.\n");
    sig_serial("LOADER-SIGNATURES ignored ");
    sig_serial(shown);
    sig_serial("\r\n");
}

void sig_filter_options(char* options) {
    if (options && sig_secure_boot())
        sig_safe_options(options, say_dropped, nullptr);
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

// A name from the registry can be longer than a message has room for. The messages keep its first letters.
static char* stpcpy_name(char* p, const wchar_t* name) {
    wchar_t cut[61];
    size_t len = 0;

    while (len < 60 && name[len]) {
        cut[len] = name[len];
        len++;
    }
    cut[len] = 0;
    p = stpcpy_utf16(p, cut);
    return name[len] ? stpcpy(p, "...") : p;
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

    char s[640], *p;
    p = stpcpy(s, "LOADER-SIGNATURES refused ");
    p = stpcpy_name(p, current_name);
    p = stpcpy(p, ": ");
    p = stpcpy(p, sig_reason(result));
    p = stpcpy(p, "\r\n");
    sig_serial(s);

    p = stpcpy(s, "\nWindows will not start. ");
    p = stpcpy_name(p, current_name);
    p = stpcpy(p, " failed the signature check:\n");
    p = stpcpy(p, sig_reason(result));
    p = stpcpy(p, ".\n");
    p = stpcpy(p, sig_advice(result));
    p = stpcpy(p, "\n\n");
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
    sig_serial(s);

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

// SPDX-License-Identifier: LGPL-3.0-or-later
