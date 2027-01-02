/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */

#include <string.h>
#include "config.h"
#include "once.h"
#include "misc.h"
#include "menu/print.h"

static const wchar_t choice_name[] = L"WindowsOnBtrfsStartOnce", mark_name[] = L"WindowsOnBtrfsLoader";
static EFI_GUID ours = { 0x6d0a7f15, 0x2b43, 0x4c9e, { 0x8f, 0x61, 0x0e, 0x57, 0xb2, 0x94, 0xd8, 0x3c } };

static once_choice wanted;
static bool have;

void once_take() {
    EFI_RUNTIME_SERVICES* rt = systable->RuntimeServices;
    UINT32 attributes;
    UINTN size = sizeof(wanted);

    have = false;

    EFI_STATUS Status = rt->GetVariable((CHAR16*)choice_name, &ours, &attributes, &size, &wanted);
    if (Status == EFI_NOT_FOUND)
        return;

    bool good = !EFI_ERROR(Status) && size == sizeof(wanted) && wanted.version == ONCE_VERSION && wanted.zero == 0 && wanted.subvol != 0;

    rt->SetVariable((CHAR16*)choice_name, &ours, 0, 0, nullptr);

    // Some firmware says that it removed a variable, and still has it. Then this snapshot would start again and again.
    once_choice again;

    size = sizeof(again);
    have = good && rt->GetVariable((CHAR16*)choice_name, &ours, &attributes, &size, &again) == EFI_NOT_FOUND;
}

void once_leave_mark() {
    EFI_RUNTIME_SERVICES* rt = systable->RuntimeServices;
    static_assert(sizeof(LOADER_VERSION) <= sizeof(loader_mark::build));
    loader_mark mark = { LOADER_MARK_VERSION, LOADER_CAN_START_ONCE | LOADER_CAN_READ_SIGNER_CHOICE | LOADER_CAN_NAME_PARTITION, LOADER_VERSION };

    // A variable with this name and other attributes would refuse ours.
    rt->SetVariable((CHAR16*)mark_name, &ours, 0, 0, nullptr);
    rt->SetVariable((CHAR16*)mark_name, &ours, EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS, sizeof(mark), &mark);
}

bool read_disk_id(const char* arc_name, uint8_t id[16]) {
    static const char prefix[] = "btrfs(";

    if (!arc_name || strnicmp(arc_name, prefix, sizeof(prefix) - 1))
        return false;

    const char* s = arc_name + sizeof(prefix) - 1;

    for (unsigned int digits = 0; digits < 32; s++) {
        uint8_t v;

        if (*s >= '0' && *s <= '9')
            v = *s - '0';
        else if (*s >= 'a' && *s <= 'f')
            v = *s - 'a' + 10;
        else if (*s >= 'A' && *s <= 'F')
            v = *s - 'A' + 10;
        else if (*s == '-')
            continue;
        else
            return false;

        id[digits / 2] = (uint8_t)(id[digits / 2] << 4 | v);
        digits++;
    }

    return true;
}

// Starting a snapshot throws away the session of a hibernated Windows. Only a person may choose that.
static bool windows_sleeps(char* system_path) {
    EFI_FILE_IO_INTERFACE* fs;
    EFI_FILE_HANDLE file;
    EFI_HANDLE handle = nullptr;
    char *arc_name, *path;

    if (EFI_ERROR(parse_arc_name(systable->BootServices, system_path, &fs, &arc_name, &path, &handle)))
        return true;

    EFI_STATUS Status = open_hiberfil(fs, &file);

    if (EFI_ERROR(Status))
        return Status != EFI_NOT_FOUND && Status != EFI_END_OF_FILE;

    file->Close(file);

    return !memcmp(hiberfil_header, "HIBR", 4) || !memcmp(hiberfil_header, "RSTR", 4);
}

unsigned int once_find(const boot_option* options, unsigned int num) {
    for (unsigned int i = 0; have && i < num; i++) {
        uint8_t disk[16];

        if (options[i].snapshot && options[i].subvol == wanted.subvol && read_disk_id(options[i].system_path, disk) &&
            !memcmp(disk, wanted.disk, sizeof(disk)))
            return windows_sleeps(options[i].system_path) ? num : i;
    }

    return num;
}

bool once_announce(const boot_option* option) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_EVENT events[] = { systable->ConIn->WaitForKey, nullptr };
    EFI_INPUT_KEY key;
    UINTN index = 1;

    print_string("Starting the snapshot \"");
    print_string(option->name);
    print_string("\". For the menu, press a key.\n");

    if (EFI_ERROR(bs->CreateEvent(EVT_TIMER, TPL_CALLBACK, nullptr, nullptr, &events[1])))
        return true;

    bs->SetTimer(events[1], TimerRelative, 2 * 10000000);
    bs->WaitForEvent(2, events, &index);
    bs->CloseEvent(events[1]);

    if (index != 0)
        return true;

    systable->ConIn->ReadKeyStroke(systable->ConIn, &key);

    return false;
}
