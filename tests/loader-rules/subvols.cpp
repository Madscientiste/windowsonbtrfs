// The list of snapshots goes from btrfs.efi to the loader, and one of them can be from an older version.
#include <efi.h>
#include <stddef.h>
#include "quibbleproto.h"

struct first_version {
    UINT64 id, created;
    BOOLEAN readonly, is_default;
    char name[256];
};

int main() {
    return sizeof(EFI_SUBVOL_INFO) != sizeof(first_version) || offsetof(EFI_SUBVOL_INFO, name) != offsetof(first_version, name) ||
           sizeof(EFI_SUBVOL_INFO::name) != sizeof(first_version::name) || offsetof(EFI_SUBVOL_INFO, owner) < sizeof(first_version::name);
}
