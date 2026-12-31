/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */

#include <stdbool.h>
#include <string.h>
#include "sleepnote.h"
#include "misc.h"
#include "menu/print.h"
#include "btrfs/btrfs.h"

extern "C" uint32_t calc_crc32c(uint32_t seed, const uint8_t* msg, unsigned int msglen);

static const wchar_t note_name[] = L"WindowsOnBtrfsSleep";
static const UINT32 note_attributes = EFI_VARIABLE_NON_VOLATILE | EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS;

sleeping_disk judge_sleeping_disk(const sleep_note* note, const uint8_t* raw) {
    static const uint8_t nothing[sizeof(note->csum)] = {};
    const auto* sb = (const superblock*)raw;

    if (!note || !raw || note->version != SLEEP_NOTE_VERSION || sb->magic != BTRFS_MAGIC)
        return DISK_UNKNOWN;

    // Only an older driver leaves the loader's own note there. It looks at the disk after the wake, and until then
    // Windows has no place for a crash dump.
    if (note->writer == SLEEP_NOTE_LOADER)
        return DISK_SAME;

    if (note->writer != SLEEP_NOTE_DRIVER || !memcmp(note->csum, nothing, sizeof(nothing)))
        return DISK_UNKNOWN;

    // The driver compares the same after a wake. The checksum covers the whole superblock, and so each change.
    if (memcmp(note->csum, sb->checksum, sizeof(sb->checksum)))
        return DISK_CHANGED;

    // A write that stopped halfway can leave the old checksum above new contents.
    if (sb->csum_type == CSUM_TYPE_CRC32C) {
        uint32_t csum = ~calc_crc32c(0xffffffff, raw + sizeof(sb->checksum), sizeof(*sb) - sizeof(sb->checksum));

        if (memcmp(&csum, sb->checksum, sizeof(csum)))
            return DISK_UNKNOWN;
    }

    return DISK_SAME;
}

// The variable belongs to one disk, so the disk's ID takes the place of the vendor's.
struct disk_state {
    uint8_t* raw = nullptr; // the first superblock
    EFI_GUID id;
    sleep_note note;
    bool has_note = false;

    explicit disk_state(EFI_HANDLE disk) {
        EFI_BOOT_SERVICES* bs = systable->BootServices;
        EFI_GUID guid = EFI_BLOCK_IO_PROTOCOL_GUID;
        EFI_BLOCK_IO_PROTOCOL* block;
        UINT32 attributes;
        UINTN size = sizeof(note);

        if (EFI_ERROR(bs->HandleProtocol(disk, &guid, (void**)&block)) || block->Media->BlockSize == 0)
            return;

        UINTN block_size = block->Media->BlockSize;
        UINTN length = (sizeof(superblock) + block_size - 1) / block_size * block_size;

        if (EFI_ERROR(bs->AllocatePool(EfiLoaderData, length, (void**)&raw))) {
            raw = nullptr;
            return;
        }

        if (EFI_ERROR(block->ReadBlocks(block, block->Media->MediaId, superblock_addrs[0] / block_size, length, raw))) {
            bs->FreePool(raw);
            raw = nullptr;
            return;
        }

        memcpy(&id, &((superblock*)raw)->uuid, sizeof(id));
        has_note = !EFI_ERROR(systable->RuntimeServices->GetVariable((CHAR16*)note_name, &id, &attributes, &size, &note)) &&
                   size == sizeof(note);
    }

    ~disk_state() {
        if (raw)
            systable->BootServices->FreePool(raw);
    }

    void remove() {
        if (raw)
            systable->RuntimeServices->SetVariable((CHAR16*)note_name, &id, 0, 0, nullptr);
    }
};

sleeping_disk look_at_sleeping_disk(EFI_HANDLE disk) {
    disk_state state(disk);

    return judge_sleeping_disk(state.has_note ? &state.note : nullptr, state.raw);
}

void begin_sleep_note(EFI_HANDLE disk) {
    static const sleep_note fresh = { SLEEP_NOTE_VERSION, SLEEP_NOTE_LOADER, {} };
    disk_state state(disk);

    if (!state.raw || (state.has_note && !memcmp(&state.note, &fresh, sizeof(fresh))))
        return;

    // The firmware refuses new attributes for a variable that exists. A failure leaves no note, which counts as a doubt.
    state.remove();
    systable->RuntimeServices->SetVariable((CHAR16*)note_name, &state.id, note_attributes, sizeof(fresh), (void*)&fresh);
}

void remove_sleep_note(EFI_HANDLE disk) {
    disk_state(disk).remove();
}

const char* tell_disk_changed(sleeping_disk verdict) {
    print_string(verdict == DISK_CHANGED ? "Another system changed this disk while Windows was hibernated.\n"
                                         : "This disk may have changed while Windows was hibernated.\n");
    print_string("To protect the files, Windows starts fresh. Programs that were open are closed.\n");
    systable->BootServices->Stall(5000000); // long enough to read it

    return verdict == DISK_CHANGED ? "changed" : "unknown";
}
