// See test.sh. main DISK: a fresh btrfs disk.
#include <stdio.h>
#include <string.h>
#include <fstream>
#include <functional>
#include <map>
#include <string>
#include <vector>
#include "misc.h"
#include "btrfs/btrfs.h"
#include "menu/print.h"
#include "start/sleepnote.h"

extern "C" uint32_t calc_crc32c(uint32_t seed, const uint8_t* msg, unsigned int msglen);

static std::vector<uint8_t> disk;
static std::map<std::string, std::string> variables; // by the vendor's ID
static bool disk_fails, firmware_full, firmware_fails;
static int failures;

static EFI_STATUS EFIAPI read_blocks(EFI_BLOCK_IO_PROTOCOL* This, UINT32, EFI_LBA lba, UINTN size, VOID* out) {
    if (disk_fails || (This->Media->IoAlign > 1 && (uintptr_t)out % This->Media->IoAlign))
        return EFI_DEVICE_ERROR;
    memcpy(out, &disk.at(lba * This->Media->BlockSize), size);
    return EFI_SUCCESS;
}
static EFI_BLOCK_IO_MEDIA media;
static EFI_BLOCK_IO_PROTOCOL block;
static EFI_STATUS EFIAPI handle_protocol(EFI_HANDLE, EFI_GUID*, VOID** out) {
    *out = &block;
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI allocate_pages(EFI_ALLOCATE_TYPE, EFI_MEMORY_TYPE, UINTN pages, EFI_PHYSICAL_ADDRESS* out) {
    *out = (EFI_PHYSICAL_ADDRESS)aligned_alloc(EFI_PAGE_SIZE, pages * EFI_PAGE_SIZE);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI free_pages(EFI_PHYSICAL_ADDRESS pages, UINTN) {
    free((void*)pages);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI stall(UINTN) { return EFI_SUCCESS; }
static EFI_STATUS EFIAPI get_variable(CHAR16*, EFI_GUID* id, UINT32*, UINTN* size, VOID* out) {
    if (firmware_fails)
        return EFI_DEVICE_ERROR;
    auto found = variables.find(std::string((char*)id, sizeof(*id)));
    if (found == variables.end())
        return EFI_NOT_FOUND;
    if (found->second.size() > *size)
        return EFI_BUFFER_TOO_SMALL;
    *size = found->second.size();
    memcpy(out, found->second.data(), *size);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI set_variable(CHAR16*, EFI_GUID* id, UINT32, UINTN size, VOID* data) {
    std::string key((char*)id, sizeof(*id));
    if (size == 0)
        return variables.erase(key) ? EFI_SUCCESS : EFI_NOT_FOUND;
    if (firmware_full)
        return EFI_OUT_OF_RESOURCES;
    variables[key] = std::string((char*)data, size);
    return EFI_SUCCESS;
}
static EFI_BOOT_SERVICES boot;
static EFI_RUNTIME_SERVICES runtime;
static EFI_SYSTEM_TABLE table;
EFI_SYSTEM_TABLE* systable = &table;
void print_string(std::string_view) {}

static superblock* sb() { return (superblock*)&disk[superblock_addrs[0]]; }
static void sign() {
    uint32_t csum = ~calc_crc32c(0xffffffff, (uint8_t*)sb() + 32, sizeof(superblock) - 32);
    memcpy(sb()->checksum, &csum, sizeof(csum));
}
// What the driver does right before hibernation.
static void driver_note() {
    sleep_note note = { SLEEP_NOTE_VERSION, SLEEP_NOTE_DRIVER, {} };
    memcpy(note.csum, sb()->checksum, sizeof(note.csum));
    set_variable(nullptr, (EFI_GUID*)&sb()->uuid, 0, sizeof(note), &note);
}

// Each case starts from the same disk, with a Windows that hibernated.
static void expect(const char* what, sleeping_disk wanted, std::function<void()> change) {
    static const char* const names[] = { "wake", "fresh: changed", "fresh: unknown" };
    static const std::vector<uint8_t> before = disk;

    disk = before;
    variables.clear();
    disk_fails = firmware_full = firmware_fails = false;
    begin_sleep_note(nullptr);
    driver_note();
    change();

    sleeping_disk got = look_at_sleeping_disk(nullptr);
    printf("%s  %-60s %s\n", got == wanted ? "ok  " : "FAIL", what, names[got]);
    failures += got != wanted;
}

int main(int, char** argv) {
    std::ifstream file(argv[1], std::ios::binary);
    disk.resize(superblock_addrs[0] + 65536);
    file.read((char*)disk.data(), disk.size());

    media.BlockSize = 512;
    block.Media = &media;
    block.ReadBlocks = read_blocks;
    boot.HandleProtocol = handle_protocol;
    boot.AllocatePages = allocate_pages;
    boot.FreePages = free_pages;
    boot.Stall = stall;
    runtime.GetVariable = get_variable;
    runtime.SetVariable = set_variable;
    table.BootServices = &boot;
    table.RuntimeServices = &runtime;

    expect("nothing changed", DISK_SAME, [] {});
    expect("nothing changed, on a disk with sectors of 4096 bytes", DISK_SAME, [] { media.BlockSize = 4096; });
    media.BlockSize = 512;
    expect("nothing changed, on a disk that wants its buffers aligned to 64 KB", DISK_SAME, [] { media.IoAlign = 65536; });
    media.IoAlign = 0;
    expect("Linux saved its changes", DISK_CHANGED, [] { sb()->generation++; sign(); });
    expect("Linux only wrote its log, with the same generation", DISK_CHANGED, [] { sb()->log_tree_addr = 0x1234000; sign(); });
    expect("a write stopped halfway, below the old checksum", DISK_UNKNOWN, [] { sb()->root_tree_addr++; });
    expect("the disk can't be read", DISK_UNKNOWN, [] { disk_fails = true; });
    expect("another file system took the disk", DISK_UNKNOWN, [] { sb()->magic = 0; });
    expect("the firmware can't read the note", DISK_UNKNOWN, [] { firmware_fails = true; });
    expect("Windows hibernated before this boot loader was installed", DISK_SAME, [] { variables.clear(); });
    expect("a session that nobody could read or wipe before", DISK_UNKNOWN, [] { doubt_sleep_note(nullptr); });
    expect("the same, when it had no note", DISK_UNKNOWN, [] {
        variables.clear();
        doubt_sleep_note(nullptr);
    });
    expect("the driver did not know the state of the disk", DISK_UNKNOWN, [] {
        memset(sb()->checksum, 0, 32);
        driver_note();
    });
    expect("a note of a later version", DISK_UNKNOWN, [] { variables.begin()->second[0]++; });
    expect("a note that is too short", DISK_UNKNOWN, [] { variables.begin()->second.resize(20); });
    expect("Windows has an older driver, which leaves no note", DISK_SAME, [] {
        begin_sleep_note(nullptr);
        sb()->generation++;
        sign();
    });
    expect("the firmware had no room for the loader's note", DISK_SAME, [] {
        firmware_full = true;
        begin_sleep_note(nullptr);
    });
    expect("the older boot loader started Windows", DISK_SAME, [] { remove_sleep_note(nullptr); });
    expect("the note is of another disk", DISK_SAME, [] { sb()->uuid.uuid[0]++; sign(); });

    puts(failures ? "FAIL" : "PASS");
    return failures != 0;
}
