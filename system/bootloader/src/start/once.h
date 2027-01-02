/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */
#pragma once

#include <stdint.h>
#include "quibble.h"

// The snapshot that WoB Manager asks for at the next start, and only at that one. "wob-snapshot start" writes the choice
// into a firmware variable. Its other half is apps/recovery/src/once.rs.

typedef struct {
    uint32_t version;
    uint32_t zero;
    uint8_t disk[16]; // the ID of the btrfs disk
    uint64_t subvol;
} once_choice;

// What Windows can read about the loader that started it. It is gone after the next restart.
typedef struct {
    uint32_t version;
    uint32_t can; // LOADER_CAN_...
    char build[56]; // LOADER_VERSION, and zeros
} loader_mark;

#define ONCE_VERSION 1
#define LOADER_MARK_VERSION 1
#define LOADER_CAN_START_ONCE 1
#define LOADER_CAN_READ_SIGNER_CHOICE 2 // it starts a Windows that refuses our driver policy by itself
#define LOADER_CAN_NAME_PARTITION 4 // its own start also works with a driver that makes no disk device for btrfs(ID)

// Uses the choice up, before anything can go wrong. A choice that can't be removed doesn't count.
void once_take();
void once_leave_mark();
// Its place in the menu, or num when nothing in the menu fits, or a hibernated Windows waits.
unsigned int once_find(const boot_option* options, unsigned int num);
// Names it on the screen. Returns false when a person wants the menu instead.
bool once_announce(const boot_option* option);

// Reads the ID in "btrfs(ID)\Windows". Returns false when it is no such name.
bool read_disk_id(const char* arc_name, uint8_t id[16]);
