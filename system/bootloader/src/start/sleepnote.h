/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */
#pragma once

#include <stdint.h>
#include <efi.h>

// Tells whether another system changed the disk since Windows hibernated. After a wake, Windows can write a crash dump
// to old places on the disk before our driver has looked, so the loader has to look first.

// A firmware variable, one per btrfs disk. The driver has the same in sleepnote.c.
typedef struct {
    uint32_t version;
    uint32_t writer;
    uint8_t csum[32]; // of the first superblock when Windows went to sleep, or zeros
} sleep_note;

#define SLEEP_NOTE_VERSION 1
#define SLEEP_NOTE_LOADER 0 // this start began with a loader that looks
#define SLEEP_NOTE_DRIVER 1

typedef enum { DISK_SAME,
               DISK_CHANGED,
               DISK_UNKNOWN } sleeping_disk;

// note and superblock are NULL when they could not be read.
sleeping_disk judge_sleeping_disk(const sleep_note* note, const uint8_t* superblock);

sleeping_disk look_at_sleeping_disk(EFI_HANDLE disk);
// Windows starts without a saved session, so what the note says is over.
void begin_sleep_note(EFI_HANDLE disk);
// A session may still be there that nobody can judge now. It must not wake later.
void doubt_sleep_note(EFI_HANDLE disk);
void remove_sleep_note(EFI_HANDLE disk);
// Says on the screen why Windows starts fresh, and returns the word for the boot log.
const char* tell_disk_changed(sleeping_disk verdict);
