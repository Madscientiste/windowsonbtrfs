/* Before hibernation, this leaves a note for our boot loader: the state of the disk. The loader wakes Windows only when
 * the disk is still the same. Windows can write a crash dump to old places before check_disks in sleep.c has looked. */

#include "btrfs_drv.h"

extern LIST_ENTRY VcbList;

// The same as in the boot loader's sleepnote.h. It is a firmware variable, with the disk's ID as its vendor.
typedef struct {
    uint32_t version;
    uint32_t writer;
    uint8_t csum[32]; // of the first superblock, or zeros when we don't know it
} sleep_note;

#define SLEEP_NOTE_VERSION 1
#define SLEEP_NOTE_LOADER 0 // this start began with a loader that looks
#define SLEEP_NOTE_DRIVER 1

#define NOTE_NON_VOLATILE 1
#define NOTE_BOOT_ACCESS 2
#define NOTE_RUNTIME_ACCESS 4

static NTSTATUS write_note(const uint8_t* csum) {
    NTSTATUS(__stdcall * set_variable)(PUNICODE_STRING, LPGUID, PVOID, ULONG, ULONG);
    sleep_note note = { SLEEP_NOTE_VERSION, SLEEP_NOTE_DRIVER, { 0 } };
    UNICODE_STRING func, name;
    GUID disk;

    RtlInitUnicodeString(&func, L"ExSetFirmwareEnvironmentVariable");
    set_variable = MmGetSystemRoutineAddress(&func);
    if (!set_variable)
        return STATUS_NOT_SUPPORTED;

    RtlInitUnicodeString(&name, L"WindowsOnBtrfsSleep");
    RtlCopyMemory(&disk, boot_uuid, sizeof(disk));
    RtlCopyMemory(note.csum, csum, sizeof(note.csum));

    return set_variable(&name, &disk, &note, sizeof(note), NOTE_NON_VOLATILE | NOTE_BOOT_ACCESS | NOTE_RUNTIME_ACCESS);
}

static bool loader_looks(void) {
    NTSTATUS(__stdcall * get_variable)(PUNICODE_STRING, LPGUID, PVOID, PULONG, PULONG);
    static const uint8_t unknown[32] = { 0 };
    sleep_note note;
    ULONG len = sizeof(note);
    UNICODE_STRING func, name;
    GUID disk;
    NTSTATUS Status;

    RtlInitUnicodeString(&func, L"ExGetFirmwareEnvironmentVariable");
    get_variable = MmGetSystemRoutineAddress(&func);
    if (!get_variable)
        return false;

    RtlInitUnicodeString(&name, L"WindowsOnBtrfsSleep");
    RtlCopyMemory(&disk, boot_uuid, sizeof(disk));

    Status = get_variable(&name, &disk, &note, &len, NULL);
    if (!NT_SUCCESS(Status) || len != sizeof(note) || note.version != SLEEP_NOTE_VERSION || note.writer != SLEEP_NOTE_LOADER)
        return false;

    // From here on, the loader must not take us for an older driver. If the note before hibernation then fails, this
    // one makes Windows start fresh.
    return NT_SUCCESS(write_note(unknown));
}

// Windows keeps the place of a crash dump through hibernation, and can write there before check_disks in sleep.c has
// looked. So only the disk that the boot loader looks at may hold dumps, and only when this start began with a loader
// that does.
bool may_write_dumps(device_extension* Vcb) {
    enum { NOT_ASKED,
           ASKING,
           NO,
           YES };
    static LONG answer = NOT_ASKED;

    if (RtlCompareMemory(Vcb->superblock.fsid, boot_uuid, BTRFS_UUID_SIZE) != BTRFS_UUID_SIZE)
        return false;

    // Windows asks more than once, and the first time changes the note.
    if (InterlockedCompareExchange(&answer, ASKING, NOT_ASKED) == NOT_ASKED) {
        bool looks = loader_looks();

        if (!looks)
            WARN("the boot loader does not look at the disk before waking Windows, so there are no crash dumps\n");

        InterlockedExchange(&answer, looks ? YES : NO);
    }

    return InterlockedCompareExchange(&answer, NO, NO) == YES;
}

// No write may be on its way any more. If this fails, the note stays an older one. It fits no disk that changed since,
// so the loader starts Windows fresh.
void leave_sleep_note(void) {
    for (LIST_ENTRY* le = VcbList.Flink; le != &VcbList; le = le->Flink) {
        device_extension* Vcb = CONTAINING_RECORD(le, device_extension, list_entry);
        NTSTATUS Status;

        // Windows can't hibernate to a volume of several disks.
        if (Vcb->superblock.num_devices != 1 || IsListEmpty(&Vcb->devices) ||
            RtlCompareMemory(Vcb->superblock.fsid, boot_uuid, BTRFS_UUID_SIZE) != BTRFS_UUID_SIZE)
            continue;

        Status = write_note(CONTAINING_RECORD(Vcb->devices.Flink, device, list_entry)->written_csum);
        if (!NT_SUCCESS(Status))
            ERR("could not leave a note for the boot loader before hibernation: %08lx\n", Status);
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
