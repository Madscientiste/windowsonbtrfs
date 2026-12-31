// Runs our boot loader's own start of Windows on Linux, up to the point where it needs the real processor.
// main FOLDER GARBAGE [PLACE [cut]]: FOLDER holds Windows/System32 with the registry file and the drivers. GARBAGE is a byte.
// PLACE is where each large block still holds a piece of another kernel, which reads the Secure Boot state at 0x88.
// With "cut", the firmware's table about the computer is damaged.
// Each block the loader asks for is separate and full of garbage, so the sanitizers see every wrong access.
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <dirent.h>
#include <sys/stat.h>
#include <fstream>
#include <iterator>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>
#include "misc.h"
#include "quibble.h"
#include "menu/print.h"
#include "start/fault.h"
#include "start/peload.h"
#include "start/reg.h"

void test_boot(EFI_SYSTEM_TABLE* st, EFI_FILE_HANDLE root, void* screen, unsigned int width, unsigned int height,
               unsigned int width_cm, EFI_REGISTRY_PROTOCOL** reg, EFI_PE_LOADER_PROTOCOL** pe);

static jmp_buf finished;
static int garbage;
static size_t leftover;
static bool complete;
static EFI_REGISTRY_PROTOCOL* reg;
static EFI_PE_LOADER_PROTOCOL* pe;

static EFI_STATUS EFIAPI allocate_pages(EFI_ALLOCATE_TYPE, EFI_MEMORY_TYPE, UINTN pages, EFI_PHYSICAL_ADDRESS* out) {
    void* p = aligned_alloc(4096, pages * 4096);
    memset(p, garbage, pages * 4096);
    if (leftover && leftover + 20 <= pages * 4096)
        memcpy((char*)p + leftover, "\x8b\x53\x40\x85\xd2\x74\x1f\x8b\x4b\x3c\x48\x81\xc1\x88\0\0\0\x48\x03\xcb", 20);
    *out = (EFI_PHYSICAL_ADDRESS)p;
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI free_pages(EFI_PHYSICAL_ADDRESS p, UINTN) { free((void*)p); return EFI_SUCCESS; }
static EFI_STATUS EFIAPI allocate_pool(EFI_MEMORY_TYPE, UINTN size, VOID** out) {
    *out = malloc(size);
    memset(*out, garbage, size);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI free_pool(VOID* p) { free(p); return EFI_SUCCESS; }
static EFI_STATUS EFIAPI install(EFI_HANDLE* handle, EFI_GUID* guid, EFI_INTERFACE_TYPE, VOID* interface) {
    *handle = interface;
    EFI_GUID registry = WINDOWS_REGISTRY_PROTOCOL;
    if (!memcmp(guid, &registry, sizeof(registry)))
        reg = (EFI_REGISTRY_PROTOCOL*)interface;
    else
        pe = (EFI_PE_LOADER_PROTOCOL*)interface;
    return EFI_SUCCESS;
}
// The firmware refuses anything that is not a handle, and then the service stays.
static EFI_STATUS EFIAPI uninstall(EFI_HANDLE handle, EFI_GUID*, VOID* interface) {
    return handle == interface ? EFI_SUCCESS : EFI_INVALID_PARAMETER;
}
static EFI_STATUS EFIAPI handle_protocol(EFI_HANDLE, EFI_GUID*, VOID**) { return EFI_NOT_FOUND; }
static EFI_STATUS EFIAPI locate_handles(EFI_LOCATE_SEARCH_TYPE, EFI_GUID*, VOID*, UINTN* count, EFI_HANDLE** out) {
    *count = 0;
    *out = (EFI_HANDLE*)malloc(1);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI locate_protocol(EFI_GUID*, VOID*, VOID**) { return EFI_NOT_FOUND; }
static EFI_STATUS EFIAPI get_time(EFI_TIME* now, EFI_TIME_CAPABILITIES*) {
    memset(now, 0, sizeof(*now));
    now->Year = 2026;
    now->Month = now->Day = 1;
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI stall(UINTN) { return EFI_SUCCESS; }

// The firmware's table about the computer, at the very end of its memory.
alignas(4096) static char smbios_page[4096];
static const char smbios[] = "\x00\x06\0\0\x01\x01Test1.23\0\0\x7f\x04\x01\0\0"; // the compiler adds the last 0
static EFI_CONFIGURATION_TABLE smbios_entry(bool cut) {
    const uint32_t size = sizeof(smbios) - cut;
    static SMBIOS3_TABLE_HEADER entry = { { '_', 'S', 'M', '3', '_' }, 0, 24, 3, 4, 0, 1, 0, size, (uint64_t)smbios_page + 4096 - size };
    memcpy(smbios_page + 4096 - size, smbios, size);
    for (size_t i = 0; i < sizeof(entry); i++)
        entry.Checksum -= i == 5 ? 0 : ((uint8_t*)&entry)[i];
    return { SMBIOS3_TABLE_GUID, &entry };
}

// The laptop's memory, as its Linux shows it.
static EFI_STATUS EFIAPI memory_map(UINTN* size, EFI_MEMORY_DESCRIPTOR* map, UINTN* key, UINTN* step, UINT32* version) {
    static const UINT64 parts[][2] = {{0x100000, 0x59f9b000}, {0x5a89b000, 0x5c6bf000}, {0x100000000, 0x880000000}};
    UINTN had = *size;
    *size = (1 + sizeof(parts) / sizeof(*parts)) * sizeof(*map);
    *step = sizeof(*map);
    *key = 1;
    *version = 1;
    if (had < *size)
        return EFI_BUFFER_TOO_SMALL;
    memset(map, 0, *size);
    for (auto& part : parts)
        *map++ = {EfiConventionalMemory, 0, part[0], 0, (part[1] - part[0]) / 4096, EFI_MEMORY_WB};
    *map = { EfiReservedMemoryType, 0, (UINT64)smbios_page, 0, 1, 0 };
    return EFI_SUCCESS;
}

struct host_file {
    EFI_FILE pub;
    std::string path;
    std::vector<char> data;
    size_t pos;
};

static std::string narrow(const CHAR16* s) {
    std::string out;
    for (; *s; s++)
        out += *s == '\\' ? '/' : (char)*s;
    return out;
}

// Windows ignores the case of names, and so does the btrfs reader for this test.
static bool find(std::string& at, const std::string& name) {
    std::istringstream parts(name);
    for (std::string part; std::getline(parts, part, '/');) {
        DIR* dir = opendir(at.c_str());
        dirent* entry = nullptr;
        while (dir && (entry = readdir(dir)) && strcasecmp(entry->d_name, part.c_str())) {
        }
        if (entry)
            at += std::string("/") + entry->d_name;
        if (dir)
            closedir(dir);
        if (!entry)
            return false;
    }
    return true;
}

static EFI_STATUS EFIAPI file_open(EFI_FILE_HANDLE dir, EFI_FILE_HANDLE* out, CHAR16* name, UINT64, UINT64);
static EFI_STATUS EFIAPI file_close(EFI_FILE_HANDLE f) { delete (host_file*)f; return EFI_SUCCESS; }
static EFI_STATUS EFIAPI file_seek(EFI_FILE_HANDLE f, UINT64 pos) { ((host_file*)f)->pos = pos; return EFI_SUCCESS; }
static EFI_STATUS EFIAPI file_read(EFI_FILE_HANDLE h, UINTN* size, VOID* out) {
    auto f = (host_file*)h;
    *size = std::min<size_t>(*size, f->data.size() - f->pos);
    if (*size)
        memcpy(out, f->data.data() + f->pos, *size);
    f->pos += *size;
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI file_info(EFI_FILE_HANDLE h, EFI_GUID*, UINTN* size, VOID* out) {
    auto f = (host_file*)h;
    std::string name = f->path.substr(f->path.rfind('/') + 1);
    UINTN needed = sizeof(EFI_FILE_INFO) + name.size() * 2 + 2;
    if (*size < needed) {
        *size = needed;
        return EFI_BUFFER_TOO_SMALL;
    }
    auto info = (EFI_FILE_INFO*)out;
    memset(info, 0, needed);
    info->Size = needed;
    info->FileSize = f->data.size();
    return EFI_SUCCESS;
}

static EFI_FILE_HANDLE new_file(std::string path, std::vector<char> data) {
    auto f = new host_file{{}, path, std::move(data), 0};
    f->pub.Open = file_open;
    f->pub.Close = file_close;
    f->pub.Read = file_read;
    f->pub.SetPosition = file_seek;
    f->pub.GetInfo = file_info;
    return &f->pub;
}

static EFI_STATUS EFIAPI file_open(EFI_FILE_HANDLE dir, EFI_FILE_HANDLE* out, CHAR16* name, UINT64, UINT64) {
    std::string path = ((host_file*)dir)->path, wanted = narrow(name);
    std::string type = wanted.size() < 4 ? "" : wanted.substr(wanted.size() - 4);
    struct stat about;

    if (!find(path, wanted)) {
        // The loader only copies these, so what they hold does not matter.
        if (strcasecmp(type.c_str(), ".nls") && strcasecmp(type.c_str(), ".ttf") && strcasecmp(type.c_str(), ".inf"))
            return EFI_NOT_FOUND;
        *out = new_file(wanted, std::vector<char>(100000, 'x'));
        return EFI_SUCCESS;
    }
    if (!stat(path.c_str(), &about) && S_ISDIR(about.st_mode)) {
        *out = new_file(path, {});
        return EFI_SUCCESS;
    }
    std::ifstream f(path, std::ios::binary);
    *out = new_file(path, std::vector<char>(std::istreambuf_iterator<char>(f), {}));
    return EFI_SUCCESS;
}

void sig_serial(const char*) {}
bool sig_secure_boot() { return false; }
bool sig_has_secure_boot() { return true; }
EFI_STATUS show_menu(EFI_SYSTEM_TABLE*, boot_option**) { return EFI_ABORTED; }
void sig_filter_options(char*) {}
void sig_start(EFI_FILE_HANDLE, bool) {}
void sig_name(const wchar_t*) {}
EFI_STATUS sig_check_file(const uint8_t*, size_t) { return EFI_SUCCESS; }
// boot() calls this once everything is loaded and laid out. After it come the page tables.
void sig_report() {
    complete = true;
    longjmp(finished, 1);
}

// FreeType's calls to the loader's own setjmp and longjmp, which take their arguments the Windows way.
int font_jumps;
asm("font_setjmp: mov %rdi, %rcx\njmp loader_setjmp\n"
    "font_longjmp: incl font_jumps(%rip)\nmov %rdi, %rcx\nmov %esi, %edx\njmp *__imp_longjmp(%rip)\n"
    ".global font_setjmp, font_longjmp\n");

// Stand-ins for start/fault.cpp, which needs the real processor. The step must still fit on the screen.
void boot_step(std::string_view what) {
    printf("step: %.*s\n", (int)what.size(), what.data());
    print_corner(what);
}
const char* current_step() { return ""; }
void catch_faults() {}
void release_faults() {}
void copy_faults(idt_entry*) {}
void fault_entries(idt_entry*, uint16_t) {}
extern "C" void loaderabort() {
    puts("FAIL: a library gave up");
    exit(1);
}

// build.sh adds a call to this in the loader's print_string.
void test_log(const char* s, size_t size) { fwrite(s, 1, size, stdout); }

int main(int argc, char** argv) {
    static EFI_BOOT_SERVICES bs;
    static EFI_RUNTIME_SERVICES rt;
    static EFI_SYSTEM_TABLE st;
    const unsigned int width = 2880, height = 1800; // on 34 cm: large letters, as on a laptop

    if (argc < 3)
        return 2;
    garbage = atoi(argv[2]);
    leftover = argc > 3 ? atol(argv[3]) : 0;
    setvbuf(stdout, nullptr, _IOLBF, 0);
    bs.AllocatePages = allocate_pages;
    bs.FreePages = free_pages;
    bs.AllocatePool = allocate_pool;
    bs.FreePool = free_pool;
    bs.InstallProtocolInterface = install;
    bs.UninstallProtocolInterface = uninstall;
    bs.HandleProtocol = handle_protocol;
    bs.LocateHandleBuffer = locate_handles;
    bs.LocateProtocol = locate_protocol;
    bs.GetMemoryMap = memory_map;
    bs.Stall = stall;
    rt.GetTime = get_time;
    st.BootServices = &bs;
    st.RuntimeServices = &rt;
    static RSDP_DESCRIPTOR acpi = { .revision = 1, .rsdt_physical_address = 0x111000, .xsdt_physical_address = 0x222000 };
    EFI_CONFIGURATION_TABLE about[] = { smbios_entry(argc > 4), { ACPI_20_TABLE_GUID, &acpi } };
    st.ConfigurationTable = about;
    st.NumberOfTableEntries = 2;
    if (!setjmp(finished))
        test_boot(&st, new_file(argv[1], {}), malloc((size_t)width * height * 4), width, height,
                  34, &reg, &pe);
    if (EFI_ERROR(pe_unregister()) || EFI_ERROR(reg_unregister())) {
        puts("FAIL: the firmware still has the loader's services");
        return 1;
    }
    puts(complete ? "COMPLETE" : "FAIL: the loader stopped early");
    return !complete;
}
