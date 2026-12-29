// Linux's permissions in Windows: the owner, the group and the mode of a file that has no Windows permissions.
// SPDX-License-Identifier: LGPL-3.0-or-later

#include "../btrfs_drv.h"

#define ALWAYS_ALLOWED (FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE)
#define OWNER_ALLOWED (ALWAYS_ALLOWED | FILE_WRITE_ATTRIBUTES | WRITE_DAC | WRITE_OWNER)
#define MAX_SID_SIZE 68
#define INHERITED (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE)

// What a new file gets from the file that it replaces.
typedef struct {
    uint32_t uid;
    uint32_t gid;
    uint32_t mode;
    bool linux_rules;
} linux_identity;

// These are Linux's root: the mode does not count for them.
static bool is_root_sid(PSID sid) {
    static const SID system = { SID_REVISION, 1, SECURITY_NT_AUTHORITY, { SECURITY_LOCAL_SYSTEM_RID } };

    return RtlEqualSid(sid, (PSID)&system) || RtlEqualSid(sid, SeExports->SeAliasAdminsSid) ||
           (*RtlSubAuthorityCountSid(sid) > 1 && *RtlSubAuthoritySid(sid, 0) == SECURITY_SERVICE_ID_BASE_RID &&
            RtlEqualMemory(&((SID*)sid)->IdentifierAuthority, &system.IdentifierAuthority, sizeof(SID_IDENTIFIER_AUTHORITY)));
}

// rwx is one digit of the mode. Windows programs have no "x" on a Linux disk, so whoever may read a file may run it.
static ACCESS_MASK rights(uint32_t rwx, bool is_dir, ACCESS_MASK always) {
    ACCESS_MASK mask = always;

    if (rwx & 4)
        mask |= FILE_READ_DATA | FILE_READ_EA | (is_dir ? 0 : FILE_EXECUTE);

    if (rwx & 2)
        mask |= FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | DELETE | (is_dir ? FILE_DELETE_CHILD : 0);

    if (rwx & 1 && is_dir)
        mask |= FILE_TRAVERSE;

    return mask;
}

// What a folder passes on. In Linux, whoever may not enter a folder can't reach the files in it. Windows does not look
// at the folders above a file, so the file itself has to refuse.
static ACCESS_MASK inside(uint32_t rwx, ACCESS_MASK mask) {
    RtlMapGenericMask(&mask, IoGetFileObjectGenericMapping());

    return rwx & 1 ? mask : mask & ALWAYS_ALLOWED;
}

static ACCESS_ALLOWED_ACE* add_ace(ACL* acl, ACCESS_ALLOWED_ACE* to, PSID sid, ACCESS_MASK mask, UCHAR flags) {
    USHORT sidlen = (USHORT)RtlLengthSid(sid);

    to->Header.AceType = ACCESS_ALLOWED_ACE_TYPE;
    to->Header.AceFlags = flags;
    to->Header.AceSize = offsetof(ACCESS_ALLOWED_ACE, SidStart) + sidlen;
    to->Mask = mask;
    RtlCopyMemory(&to->SidStart, sid, sidlen);
    acl->AceCount++;

    return (ACCESS_ALLOWED_ACE*)((uint8_t*)to + to->Header.AceSize);
}

// One entry for the file or folder itself, and one that a folder passes on.
static ACCESS_ALLOWED_ACE* add_rights(ACL* acl, ACCESS_ALLOWED_ACE* to, PSID sid, uint32_t rwx, bool is_dir, ACCESS_MASK always) {
    to = add_ace(acl, to, sid, rights(rwx, is_dir, always), 0);

    return is_dir ? add_ace(acl, to, sid, inside(rwx, FILE_ALL_ACCESS), INHERITED | INHERIT_ONLY_ACE) : to;
}

// Gives the rules of the folder, without the rights that the mode refuses. Only the owner and the group can get more.
// dacl is NULL when the folder has no rules, which means that everyone may do everything.
NTSTATUS linux_rules_acl(fcb* fcb, ACL* dacl, PSID owner, PSID group, ACL** out) {
    bool is_dir = fcb->type == BTRFS_FT_DIR;
    uint32_t mode = fcb->inode_item.mode;
    ULONG size;
    ACL* acl;
    ACCESS_ALLOWED_ACE* to;

    // room for each entry twice, and for the ten that can be added
    size = (dacl ? 2 * dacl->AclSize : sizeof(ACL)) + (10 * (sizeof(ACCESS_ALLOWED_ACE) + MAX_SID_SIZE));

    if (size > 0xfffc)
        return STATUS_INVALID_ACL;

    acl = ExAllocatePoolWithTag(PagedPool, size, ALLOC_TAG);
    if (!acl) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    RtlZeroMemory(acl, size);
    acl->AclRevision = dacl ? dacl->AclRevision : ACL_REVISION;
    acl->AclSize = (USHORT)size;
    to = (ACCESS_ALLOWED_ACE*)(acl + 1);

    if (dacl) {
        ACE_HEADER* from = (ACE_HEADER*)(dacl + 1);

        for (USHORT i = 0; i < dacl->AceCount; i++, from = (ACE_HEADER*)((uint8_t*)from + from->AceSize)) {
            bool plain = from->AceType == ACCESS_ALLOWED_ACE_TYPE || from->AceType == ACCESS_ALLOWED_CALLBACK_ACE_TYPE;
            PSID sid = &((ACCESS_ALLOWED_ACE*)from)->SidStart;

            if (!(from->AceFlags & INHERIT_ONLY_ACE)) {
                // The owner gets an entry of its own below. The other kinds that allow are for directory services.
                if ((plain && RtlEqualSid(sid, owner) && !is_root_sid(sid)) ||
                    from->AceType == ACCESS_ALLOWED_OBJECT_ACE_TYPE || from->AceType == ACCESS_ALLOWED_COMPOUND_ACE_TYPE ||
                    from->AceType == ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE)
                    continue;
            }

            RtlCopyMemory(to, from, from->AceSize);

            if (plain && !is_root_sid(sid)) {
                uint32_t rwx = (gid_has_sid(fcb->inode_item.gid, sid) ? mode >> 3 : mode) & 7;

                if (!(from->AceFlags & INHERIT_ONLY_ACE)) {
                    RtlMapGenericMask(&to->Mask, IoGetFileObjectGenericMapping());
                    to->Mask &= rights(rwx, is_dir, ALWAYS_ALLOWED);

                    if (from->AceFlags & INHERITED) {
                        to->Header.AceFlags &= ~(INHERITED | NO_PROPAGATE_INHERIT_ACE);
                        to = (ACCESS_ALLOWED_ACE*)((uint8_t*)to + from->AceSize);
                        acl->AceCount++;

                        RtlCopyMemory(to, from, from->AceSize);
                        to->Header.AceFlags |= INHERIT_ONLY_ACE;
                    }
                }

                if (to->Header.AceFlags & INHERIT_ONLY_ACE)
                    to->Mask = inside(rwx, to->Mask);
            }

            to = (ACCESS_ALLOWED_ACE*)((uint8_t*)to + from->AceSize);
            acl->AceCount++;
        }
    } else {
        to = add_rights(acl, to, SeExports->SeLocalSystemSid, 7, is_dir, FILE_ALL_ACCESS);
        to = add_rights(acl, to, SeExports->SeAliasAdminsSid, 7, is_dir, FILE_ALL_ACCESS);
        to = add_rights(acl, to, SeExports->SeWorldSid, mode & 7, is_dir, ALWAYS_ALLOWED);
    }

    if (!is_root_sid(owner))
        to = add_rights(acl, to, owner, (mode >> 6) & 7, is_dir, OWNER_ALLOWED);

    to = add_rights(acl, to, group, (mode >> 3) & 7, is_dir, ALWAYS_ALLOWED);

    acl->AclSize = (USHORT)((uint8_t*)to - (uint8_t*)acl);
    *out = acl;

    return STATUS_SUCCESS;
}

// Works the Windows permissions out again, after a change of the owner, the group or the mode.
NTSTATUS refresh_linux_rules(fcb* fcb, struct _fcb* parent, PIRP Irp) {
    SECURITY_DESCRIPTOR* old = fcb->sd;
    NTSTATUS Status;

    fcb->sd = NULL;

    if (parent && parent != fcb)
        ExAcquireResourceSharedLite(parent->Header.Resource, true);

    Status = fcb_get_sd(fcb, parent, false, Irp);

    if (parent && parent != fcb)
        ExReleaseResourceLite(parent->Header.Resource);

    if (!NT_SUCCESS(Status)) {
        if (fcb->sd)
            ExFreePool(fcb->sd);

        fcb->sd = old;
        return Status;
    }

    if (old)
        ExFreePool(old);

    return STATUS_SUCCESS;
}

static uint64_t folder_key(fcb* folder) {
    return folder->inode ^ (folder->subvol->id << 40);
}

static bool is_new_file(fcb* fcb) {
    return fcb->type == BTRFS_FT_REG_FILE && !fcb->ads && fcb->subvol->first_new_inode != 0 &&
           fcb->inode >= fcb->subvol->first_new_inode;
}

static linux_identity identity_of(fcb* fcb) {
    linux_identity id = { fcb->inode_item.uid, fcb->inode_item.gid, fcb->inode_item.mode & 07777, fcb->sd_linux };

    return id;
}

static void take_identity(fcb* fcb, struct _fcb* parent, const linux_identity* id, bool keep_sd, PIRP Irp) {
    LARGE_INTEGER time;
    struct btrfs_timespec now;

    if (fcb->inode_item.uid == id->uid && fcb->inode_item.gid == id->gid && (fcb->inode_item.mode & 07777) == id->mode &&
        !id->linux_rules)
        return;

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    fcb->inode_item.uid = id->uid;
    fcb->inode_item.gid = id->gid;
    fcb->inode_item.mode = (fcb->inode_item.mode & ~07777) | id->mode;
    fcb->inode_item.ctime = now;
    fcb->inode_item_changed = true;

    if (id->linux_rules && !keep_sd && NT_SUCCESS(refresh_linux_rules(fcb, parent, Irp))) {
        fcb->sd_dirty = true;
        fcb->sd_deleted = true;
    }

    mark_fcb_dirty(fcb);
}

// Remembers who a file belonged to when its name goes away. Many programs save a file in two steps: they move the old
// one away, then give its name to a new one. NTFS keeps the creation time in the same way, for 15 seconds.
void remember_identity(file_ref* fileref) {
    fcb* fcb = fileref->fcb;
    linux_identity id;
    UNICODE_STRING no_name = { 0, 0, NULL };

    if (fcb->type != BTRFS_FT_REG_FILE || fcb->ads || !fileref->dc || !fileref->parent || !fileref->parent->fcb->subvol)
        return;

    id = identity_of(fcb);

    // What every file of Windows has is not worth a note.
    if (!id.linux_rules && id.uid == UID_NOBODY &&
        id.mode == (inherit_mode(fileref->parent->fcb, false) & 07777 & ~(S_IXUSR | S_IXGRP | S_IXOTH)))
        return;

    FsRtlAddToTunnelCache(&fcb->Vcb->old_names, folder_key(fileref->parent->fcb), &no_name, &fileref->dc->name, false,
                          sizeof(id), &id);
}

// A new file gets a name in parent. replaced is the file that had the name until now, or NULL.
void inherit_identity(fcb* fcb, struct _fcb* parent, PUNICODE_STRING name, struct _fcb* replaced, bool keep_sd, PIRP Irp) {
    linux_identity id;
    WCHAR short_buf[13], long_buf[64];
    UNICODE_STRING short_name = { 0, sizeof(short_buf), short_buf }, long_name = { 0, sizeof(long_buf), long_buf };
    ULONG len = sizeof(id);

    // A file that was already there keeps its own.
    if (!is_new_file(fcb))
        return;

    if (replaced) {
        if (replaced->type != BTRFS_FT_REG_FILE)
            return;

        id = identity_of(replaced);
    } else {
        bool found = FsRtlFindInTunnelCache(&fcb->Vcb->old_names, folder_key(parent), name, &short_name, &long_name, &len, &id);

        // It makes its own buffer for a long name.
        if (long_name.Buffer != long_buf)
            ExFreePool(long_name.Buffer);

        if (!found || len != sizeof(id))
            return;
    }

    take_identity(fcb, parent, &id, keep_sd, Irp);
}
