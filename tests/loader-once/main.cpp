// See test.sh.
#include <stdio.h>
#include <string.h>
#include <functional>
#include <map>
#include <string>
#include "misc.h"
#include "menu/print.h"
#include "start/once.h"

struct variable {
    UINT32 attributes;
    std::string data;
};
static std::map<std::u16string, variable> variables;
static bool cant_remove, only_says_removed, cant_read, key_pressed;
static const char* hibernated; // the start of its file, or none
static std::string screen;
static int failures;

static EFI_STATUS EFIAPI get_variable(CHAR16* name, EFI_GUID*, UINT32* attributes, UINTN* size, VOID* out) {
    auto found = variables.find((char16_t*)name);
    if (found == variables.end())
        return EFI_NOT_FOUND;
    if (cant_read)
        return EFI_DEVICE_ERROR;
    if (found->second.data.size() > *size) {
        *size = found->second.data.size();
        return EFI_BUFFER_TOO_SMALL;
    }
    *attributes = found->second.attributes;
    *size = found->second.data.size();
    memcpy(out, found->second.data.data(), *size);
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI set_variable(CHAR16* name, EFI_GUID*, UINT32 attributes, UINTN size, VOID* data) {
    auto found = variables.find((char16_t*)name);
    if (size == 0) {
        if (cant_remove)
            return EFI_WRITE_PROTECTED;
        if (only_says_removed)
            return EFI_SUCCESS;
        return variables.erase((char16_t*)name) ? EFI_SUCCESS : EFI_NOT_FOUND;
    }
    if (found != variables.end() && found->second.attributes != attributes)
        return EFI_INVALID_PARAMETER;
    variables[(char16_t*)name] = { attributes, std::string((char*)data, size) };
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI create_event(UINT32, EFI_TPL, EFI_EVENT_NOTIFY, VOID*, EFI_EVENT*) { return EFI_SUCCESS; }
static EFI_STATUS EFIAPI set_timer(EFI_EVENT, EFI_TIMER_DELAY, UINT64) { return EFI_SUCCESS; }
static EFI_STATUS EFIAPI close_event(EFI_EVENT) { return EFI_SUCCESS; }
static EFI_STATUS EFIAPI wait_for_event(UINTN, EFI_EVENT*, UINTN* index) {
    *index = !key_pressed;
    return EFI_SUCCESS;
}
static EFI_STATUS EFIAPI read_key(SIMPLE_INPUT_INTERFACE*, EFI_INPUT_KEY*) {
    key_pressed = false;
    return EFI_SUCCESS;
}

static EFI_SYSTEM_TABLE table;
EFI_SYSTEM_TABLE* systable = &table;
uint8_t hiberfil_header[512];
void print_string(std::string_view s) { screen += s; }

static EFI_STATUS EFIAPI close_file(EFI_FILE_HANDLE) { return EFI_SUCCESS; }
static EFI_FILE_PROTOCOL file;
EFI_STATUS parse_arc_name(EFI_BOOT_SERVICES*, char*, EFI_FILE_IO_INTERFACE**, char**, char**, EFI_HANDLE*) { return EFI_SUCCESS; }
EFI_STATUS open_hiberfil(EFI_FILE_IO_INTERFACE*, EFI_FILE_HANDLE* out) {
    if (!hibernated)
        return EFI_NOT_FOUND;
    memcpy(hiberfil_header, hibernated, 4);
    *out = &file;
    return EFI_SUCCESS;
}

static char disk[] = "btrfs(00112233-4455-6677-8899-aabbccddeeff)\\Windows", other_disk[] = "btrfs(10112233-4455-6677-8899-aabbccddeeff)\\Windows";
static char name[] = "Today, 18:30";
static const boot_option menu[] = {
    { name, nullptr, disk, nullptr, nullptr, false, 0 },
    { name, nullptr, disk, nullptr, nullptr, true, 300 },
    { name, nullptr, disk, nullptr, nullptr, true, 0 }, // 290, of an unknown owner
    { name, nullptr, disk, nullptr, nullptr, true, 257 },
    { name, nullptr, other_disk, nullptr, nullptr, true, 280 },
};
static const char16_t choice[] = u"WindowsOnBtrfsStartOnce", mark[] = u"WindowsOnBtrfsLoader";
static once_choice good = { ONCE_VERSION, 0, { 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff }, 257 };

static void check(const char* what, bool ok) {
    printf("%s: %s\n", ok ? "ok" : "FAIL", what);
    failures += !ok;
}
static unsigned int start() {
    once_take();
    return once_find(menu, 5);
}
// Leaves the good choice, changes something, and starts twice. wanted: its place in the menu, 5 for none.
static void expect(const char* what, unsigned int wanted, std::function<void(once_choice&, std::string&)> change) {
    once_choice c = good;
    std::string bytes;
    variables.clear();
    cant_remove = only_says_removed = cant_read = false;
    hibernated = nullptr;
    change(c, bytes);
    variables[choice] = { 7, bytes.empty() ? std::string((char*)&c, sizeof(c)) : bytes };
    unsigned int first = start(), second = start();
    check(what, first == wanted && second == 5 && (cant_remove || only_says_removed || !variables.contains(choice)));
}

int main() {
    static EFI_RUNTIME_SERVICES rt;
    static EFI_BOOT_SERVICES bs;
    static SIMPLE_INPUT_INTERFACE keys;
    rt.GetVariable = get_variable;
    rt.SetVariable = set_variable;
    bs.CreateEvent = create_event;
    bs.SetTimer = set_timer;
    bs.CloseEvent = close_event;
    bs.WaitForEvent = wait_for_event;
    keys.ReadKeyStroke = read_key;
    file.Close = close_file;
    table = {};
    table.RuntimeServices = &rt;
    table.BootServices = &bs;
    table.ConIn = &keys;

    check("without a choice, the menu comes", start() == 5);
    expect("the snapshot starts once, and the next start is normal", 3, [](auto&, auto&) {});
    expect("a snapshot that is not in the menu", 5, [](auto& c, auto&) { c.subvol = 258; });
    expect("a snapshot of an unknown owner", 5, [](auto& c, auto&) { c.subvol = 290; });
    expect("number 0, which stands for an unknown owner", 5, [](auto& c, auto&) { c.subvol = 0; });
    expect("the same number on another disk", 5, [](auto& c, auto&) { c.disk[0] = 0x10; });
    expect("a choice of a later version", 5, [](auto& c, auto&) { c.version++; });
    expect("a choice with something in the empty field", 5, [](auto& c, auto&) { c.zero = 1; });
    expect("a choice that is too short", 5, [](auto& c, auto& b) { b = std::string((char*)&c, sizeof(c) - 1); });
    expect("a choice that is too long", 5, [](auto& c, auto& b) { b = std::string((char*)&c, sizeof(c)) + "x"; });
    expect("a choice that is very long", 5, [](auto&, auto& b) { b = std::string(30000, 'x'); });
    expect("the firmware can't read it", 5, [](auto&, auto&) { cant_read = true; });
    expect("the firmware can't remove it", 5, [](auto&, auto&) { cant_remove = true; });
    expect("the firmware only says that it removed it", 5, [](auto&, auto&) { only_says_removed = true; });
    expect("Windows hibernated", 5, [](auto&, auto&) { hibernated = "HIBR"; });
    expect("Windows did not finish its wake", 5, [](auto&, auto&) { hibernated = "RSTR"; });
    expect("the hibernation file is used up", 3, [](auto&, auto&) { hibernated = "WAKE"; });

    check("without a key, it goes on, and the screen names the snapshot", once_announce(&menu[3]) &&
                                                                              screen == "Starting the snapshot \"Today, 18:30\". For the menu, press a key.\n");
    key_pressed = true;
    check("with a key, the menu comes, and does not get that key", !once_announce(&menu[3]) && !key_pressed);

    variables.clear();
    variables[mark] = { 7, "left by something else" };
    once_leave_mark();
    auto* m = (loader_mark*)variables[mark].data.data();
    check("Windows can read the version of the loader, until the next restart", variables[mark].attributes == 6 &&
                                                                                    variables[mark].data.size() == 64 && m->can == (LOADER_CAN_START_ONCE | LOADER_CAN_READ_SIGNER_CHOICE | LOADER_CAN_NAME_PARTITION) && !strcmp(m->build, "1234567 2026-12-31"));

    puts(failures ? "FAIL" : "PASS");
    return failures != 0;
}
