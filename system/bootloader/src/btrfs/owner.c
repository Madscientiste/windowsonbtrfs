// Reads who made the system in a subvolume.
// SPDX-License-Identifier: LGPL-3.0-or-later

#include "owner.h"

#include <string.h>

static const char xattr_name[] = "security.NTACL";

// S-1-5-18, S-1-5-32-544, and NT SERVICE\TrustedInstaller, as they are on the disk
static const uint8_t trusted[][32] = {
    { 1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0 },
    { 1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0 },
    { 1, 6, 0, 0, 0, 0, 0, 5, 80, 0, 0, 0, 0xb5, 0x89, 0xfb, 0x38, 0x19, 0x84, 0xc2, 0xcb, 0x5c, 0x6c, 0x23, 0x6d,
      0x57, 0x00, 0x77, 0x6e, 0xc0, 0x02, 0x64, 0x87 },
};

static size_t sid_size(const uint8_t* sid) {
    return 8 + (4 * (size_t)sid[1]);
}

static uint32_t number_at(const uint8_t* at, unsigned int bytes) {
    uint32_t n = 0;

    while (bytes > 0) {
        bytes--;
        n = (n << 8) | at[bytes];
    }

    return n;
}

// A user can choose most of these bytes, so every size is checked before its use.
static void read_rights(const uint8_t* rights, size_t size, folder_owner* owner) {
    // revision, 0, flags of 2 bytes, then where the owner, the group and the two lists are
    if (size < 20 || rights[0] != 1)
        return;

    size_t at = number_at(&rights[4], 4);

    if (at < 20 || at > size || size - at < 8)
        return;

    const uint8_t* sid = &rights[at];

    if (sid[0] != 1 || sid[1] > 15 || size - at < sid_size(sid))
        return;

    owner->sid_size = (uint8_t)sid_size(sid);
    memcpy(owner->sid, sid, owner->sid_size);
    owner->known = true;
}

bool owner_from_xattrs(const void* item, size_t size, folder_owner* owner) {
    static const size_t head = 30, name_size = sizeof(xattr_name) - 1;
    const uint8_t* at = item;

    owner->known = false;
    owner->sid_size = 0;

    // Names with the same hash share one item. Each has a key, 8 bytes, the sizes of value and name, and a type.
    while (size >= head) {
        size_t value = number_at(&at[25], 2), name = number_at(&at[27], 2);

        if (size - head < name + value)
            return false;

        if (name == name_size && memcmp(&at[head], xattr_name, name_size) == 0) {
            read_rights(&at[head + name], value, owner);
            return true;
        }

        at += head + name + value;
        size -= head + name + value;
    }

    return false;
}

static subvol_owner who_owns(const folder_owner* owner, const folder_owner* normal) {
    if (!owner->known)
        return SUBVOL_OWNER_UNKNOWN;

    if (owner->sid_size == 0 && owner->uid == 0)
        return SUBVOL_OURS;

    for (unsigned int i = 0; i < sizeof(trusted) / sizeof(trusted[0]); i++) {
        if (owner->sid_size == sid_size(trusted[i]) && memcmp(trusted[i], owner->sid, owner->sid_size) == 0)
            return SUBVOL_OURS;
    }

    if (!normal->known)
        return SUBVOL_OWNER_UNKNOWN;

    if (owner->sid_size != normal->sid_size)
        return SUBVOL_OF_A_USER;

    bool same = owner->sid_size == 0 ? owner->uid == normal->uid : memcmp(owner->sid, normal->sid, owner->sid_size) == 0;

    return same ? SUBVOL_OURS : SUBVOL_OF_A_USER;
}

subvol_owner who_made(const system_owners* system, const system_owners* normal) {
    subvol_owner top = who_owns(&system->top, &normal->top), windows = who_owns(&system->windows, &normal->windows);

    if (top == SUBVOL_OF_A_USER || windows == SUBVOL_OF_A_USER)
        return SUBVOL_OF_A_USER;

    return top == SUBVOL_OURS ? windows : top;
}
