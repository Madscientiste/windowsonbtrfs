// Who made the system in a subvolume, by the owners of two of its folders. A normal user can make a subvolume with a
// Windows in it, but can't give it to the system or to the administrators. This part needs no EFI, so tests/loader-rules
// runs it on Linux.
// SPDX-License-Identifier: LGPL-3.0-or-later
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define MAX_SID_SIZE 68 // 15 numbers after the 8 bytes at the start

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    bool known;
    uint32_t uid; // from Linux, when Windows saved no owner
    uint8_t sid_size; // 0 when there is only a uid
    uint8_t sid[MAX_SID_SIZE];
} folder_owner;

typedef struct {
    folder_owner top, windows; // the top folder and its Windows folder
} system_owners;

typedef enum {
    SUBVOL_OURS,
    SUBVOL_OF_A_USER, // someone who is no administrator made it
    SUBVOL_OWNER_UNKNOWN // an owner could not be read
} subvol_owner;

// Looks in one item of a tree for the rights that Windows saved. Returns false when they are not in it. When they are,
// but make no sense, the owner is not known.
bool owner_from_xattrs(const void* item, size_t size, folder_owner* owner);

// As wob-snapshot.exe counts: the system, the administrators, Windows' installer, or who owns the same folder of the
// normal Windows. Both folders have to be ours.
subvol_owner who_made(const system_owners* system, const system_owners* normal);

#ifdef __cplusplus
}
#endif
