// Linux's permissions in Windows: the owner, the group and the mode of a file that has no Windows permissions.
// SPDX-License-Identifier: LGPL-3.0-or-later

#include "../btrfs_drv.h"

#define ALWAYS_ALLOWED (FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE)
#define OWNER_ALLOWED (ALWAYS_ALLOWED | FILE_WRITE_ATTRIBUTES | WRITE_DAC | WRITE_OWNER)
#define MAX_SID_SIZE 68
#define INHERITED (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE)

#ifndef SE_GROUP_USE_FOR_DENY_ONLY
#define SE_GROUP_USE_FOR_DENY_ONLY 0x00000010
#endif

#ifndef SE_GROUP_OWNER
#define SE_GROUP_ENABLED 0x00000004
#define SE_GROUP_OWNER 0x00000008
#endif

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

    // In a folder, Linux wants "x" too before anybody adds or removes a name.
    if (rwx & 2 && (!is_dir || rwx & 1))
        mask |= FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | DELETE | (is_dir ? FILE_DELETE_CHILD : 0);

    if (rwx & 1 && is_dir)
        mask |= FILE_TRAVERSE;

    return mask;
}

// What a folder passes on. In Linux, whoever may not enter a folder can't reach the files in it. Windows does not look
// at the folders above a file, so the file itself has to refuse. In a sticky folder, such as /tmp, only the owner of
// a file deletes or moves it.
static ACCESS_MASK inside(uint32_t rwx, ACCESS_MASK mask, bool sticky) {
    RtlMapGenericMask(&mask, IoGetFileObjectGenericMapping());

    if (sticky)
        mask &= ~DELETE;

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

// One entry for the file or folder itself, and one that a folder passes on. drop is what the entry itself may not do.
static ACCESS_ALLOWED_ACE* add_rights(ACL* acl, ACCESS_ALLOWED_ACE* to, PSID sid, uint32_t rwx, bool is_dir, ACCESS_MASK always,
                                      ACCESS_MASK drop, bool sticky) {
    to = add_ace(acl, to, sid, rights(rwx, is_dir, always) & ~drop, 0);

    return is_dir ? add_ace(acl, to, sid, inside(rwx, FILE_ALL_ACCESS, sticky), INHERITED | INHERIT_ONLY_ACE) : to;
}

// Gives the rules of the folder, without the rights that the mode refuses. Only the owner and the group can get more.
// dacl is NULL when the folder has no rules, which means that everyone may do everything.
NTSTATUS linux_rules_acl(fcb* fcb, ACL* dacl, PSID owner, PSID group, ACL** out) {
    bool is_dir = fcb->type == BTRFS_FT_DIR;
    uint32_t mode = fcb->inode_item.mode;
    bool sticky = is_dir && mode & S_ISVTX;
    ACCESS_MASK not_owner = sticky ? FILE_DELETE_CHILD : 0; // the owner of a sticky folder still deletes in it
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
                // The owner and the group get entries of their own below. The other kinds that allow are for directory services.
                if ((plain && (RtlEqualSid(sid, owner) || RtlEqualSid(sid, group)) && !is_root_sid(sid)) ||
                    from->AceType == ACCESS_ALLOWED_OBJECT_ACE_TYPE || from->AceType == ACCESS_ALLOWED_COMPOUND_ACE_TYPE ||
                    from->AceType == ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE)
                    continue;
            }

            RtlCopyMemory(to, from, from->AceSize);
            to->Header.AceFlags &= ~INHERITED_ACE;

            if (plain && !is_root_sid(sid)) {
                uint32_t rwx = (gid_has_sid(fcb->inode_item.gid, sid) ? mode >> 3 : mode) & 7;

                if (!(from->AceFlags & INHERIT_ONLY_ACE)) {
                    RtlMapGenericMask(&to->Mask, IoGetFileObjectGenericMapping());
                    to->Mask &= rights(rwx, is_dir, ALWAYS_ALLOWED) & ~not_owner;

                    if (from->AceFlags & INHERITED) {
                        to->Header.AceFlags &= ~(INHERITED | NO_PROPAGATE_INHERIT_ACE);
                        to = (ACCESS_ALLOWED_ACE*)((uint8_t*)to + from->AceSize);
                        acl->AceCount++;

                        RtlCopyMemory(to, from, from->AceSize);
                        to->Header.AceFlags &= ~INHERITED_ACE;
                        to->Header.AceFlags |= INHERIT_ONLY_ACE;
                    }
                }

                if (to->Header.AceFlags & INHERIT_ONLY_ACE)
                    to->Mask = inside(rwx, to->Mask, sticky);
            }

            to = (ACCESS_ALLOWED_ACE*)((uint8_t*)to + from->AceSize);
            acl->AceCount++;
        }
    } else {
        to = add_rights(acl, to, SeExports->SeLocalSystemSid, 7, is_dir, FILE_ALL_ACCESS, 0, false);
        to = add_rights(acl, to, SeExports->SeAliasAdminsSid, 7, is_dir, FILE_ALL_ACCESS, 0, false);
        to = add_rights(acl, to, SeExports->SeWorldSid, mode & 7, is_dir, ALWAYS_ALLOWED, not_owner, sticky);
    }

    if (!is_root_sid(owner))
        to = add_rights(acl, to, owner, (mode >> 6) & 7, is_dir, OWNER_ALLOWED, 0, sticky);

    to = add_rights(acl, to, group, (mode >> 3) & 7, is_dir, ALWAYS_ALLOWED, not_owner, sticky);

    acl->AclSize = (USHORT)((uint8_t*)to - (uint8_t*)acl);
    *out = acl;

    return STATUS_SUCCESS;
}

// The rules of this file are worked out again when somebody opens it, and those of everything in it if it is a folder.
void linux_rules_changed(fcb* fcb) {
    InterlockedExchange(&fcb->rules_version, 0);

    if (fcb->type == BTRFS_FT_DIR)
        InterlockedIncrement(&fcb->Vcb->rules_version);
}

// A copy of the rules of the folder that a file is in, so that the two are never locked together. It is NULL without a
// folder. The caller holds fileref_lock.
NTSTATUS copy_folder_rules(file_ref* fileref, SECURITY_DESCRIPTOR** out) {
    fcb* parent;
    ULONG length;
    NTSTATUS Status = STATUS_SUCCESS;

    *out = NULL;

    if (!fileref->parent)
        return STATUS_SUCCESS;

    parent = fileref->parent->fcb;

    ExAcquireResourceSharedLite(parent->Header.Resource, true);

    if (parent->sd) {
        length = RtlLengthSecurityDescriptor(parent->sd);
        *out = ExAllocatePoolWithTag(PagedPool, length, ALLOC_TAG);
        if (*out)
            RtlCopyMemory(*out, parent->sd, length);
        else {
            ERR("out of memory\n");
            Status = STATUS_INSUFFICIENT_RESOURCES;
        }
    }

    ExReleaseResourceLite(parent->Header.Resource);

    return Status;
}

static NTSTATUS work_out_rules(file_ref* fileref, LONG version, PIRP Irp) {
    fcb* fcb = fileref->fcb;
    SECURITY_DESCRIPTOR *folder, *old;
    NTSTATUS Status;

    Status = copy_folder_rules(fileref, &folder);
    if (!NT_SUCCESS(Status))
        return Status;

    // Without a folder the rules would be open to everybody.
    if (!folder)
        return STATUS_INTERNAL_ERROR;

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb->sd_linux) {
        old = fcb->sd;
        fcb->sd = NULL;

        Status = fcb_get_sd(fcb, folder, false, Irp);

        if (NT_SUCCESS(Status)) {
            fcb->rules_version = version;

            if (old)
                ExFreePool(old);
        } else {
            if (fcb->sd)
                ExFreePool(fcb->sd);

            fcb->sd = old;
            fcb->sd_linux = true;
        }
    }

    ExReleaseResourceLite(fcb->Header.Resource);
    ExFreePool(folder);

    return Status;
}

// To call before a check of the rules of a file. They depend on the folders above it, which can have changed since,
// or were not known when the file was opened by its number. The caller holds fileref_lock.
NTSTATUS current_linux_rules(file_ref* fileref, PIRP Irp) {
    LONG version = InterlockedCompareExchange(&fileref->fcb->Vcb->rules_version, 0, 0);

    while (true) {
        file_ref* highest = NULL;
        NTSTATUS Status;

        // A folder with Windows permissions does not depend on the ones above it.
        for (file_ref* fr = fileref; fr->parent && fr->fcb->sd_linux; fr = fr->parent) {
            if (fr->fcb->rules_version != version)
                highest = fr;
        }

        if (!highest)
            return STATUS_SUCCESS;

        Status = work_out_rules(highest, version, Irp);
        if (!NT_SUCCESS(Status)) {
            ERR("work_out_rules returned %08lx\n", Status);
            return Status;
        }
    }
}

static uint64_t folder_key(fcb* folder) {
    return folder->inode ^ (folder->subvol->id << 40);
}

static bool is_new_file(fcb* fcb) {
    return fcb->type == BTRFS_FT_REG_FILE && !fcb->ads && fcb->subvol->first_new_inode != 0 &&
           fcb->inode >= fcb->subvol->first_new_inode;
}

// Not setuid and setgid: they would give the new content the rights of the old file's owner. Linux drops them too.
static linux_identity identity_of(fcb* fcb) {
    linux_identity id = { fcb->inode_item.uid, fcb->inode_item.gid, fcb->inode_item.mode & 01777, fcb->sd_linux };

    return id;
}

static void take_identity(fcb* fcb, const linux_identity* id, bool keep_sd) {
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

    if (id->linux_rules && !keep_sd) {
        fcb->sd_linux = true;
        linux_rules_changed(fcb);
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
void inherit_identity(fcb* fcb, struct _fcb* parent, PUNICODE_STRING name, struct _fcb* replaced, bool keep_sd,
                      KPROCESSOR_MODE processor_mode) {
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

    // The new content would belong to that user, such as root, so only an owner that its maker could give with chown.
    // The group stays: it only keeps what the old file already shared.
    if (!NT_SUCCESS(linux_change_allowed(fcb, WRITE_DAC, processor_mode, id.uid, fcb->inode_item.gid, fcb->inode_item.mode)))
        id.uid = fcb->inode_item.uid;

    take_identity(fcb, &id, keep_sd);
}

// Windows gives any program a token that only names another account, without its password ("S4U"). Such a token is
// for identification, not to act: SeAccessCheck and the privilege checks refuse it, and so does each rule that reads
// the token itself.
bool may_act_as(PSECURITY_SUBJECT_CONTEXT subjcont) {
    return !subjcont->ClientToken || subjcont->ImpersonationLevel >= SecurityImpersonation;
}

NTSTATUS capture_caller(PSECURITY_SUBJECT_CONTEXT subjcont) {
    SeCaptureSubjectContext(subjcont);

    if (may_act_as(subjcont))
        return STATUS_SUCCESS;

    SeReleaseSubjectContext(subjcont);

    return STATUS_BAD_IMPERSONATION_LEVEL;
}

// For a request that makes a file: its owner comes from the caller's token.
NTSTATUS caller_may_act(void) {
    SECURITY_SUBJECT_CONTEXT subjcont;
    NTSTATUS Status = capture_caller(&subjcont);

    if (NT_SUCCESS(Status))
        SeReleaseSubjectContext(&subjcont);

    return Status;
}

// The Linux user that the caller's Windows account is linked to, or UID_NOBODY when it has no link.
static uint32_t linked_uid(PACCESS_TOKEN token) {
    TOKEN_USER* tu;
    uint32_t uid = UID_NOBODY;

    if (NT_SUCCESS(SeQueryInformationToken(token, TokenUser, (void**)&tu))) {
        uid = sid_to_uid(tu->User.Sid);
        ExFreePool(tu);
    }

    return uid;
}

// Most Linux systems give each user a group with the user's own number, so the caller has that one too.
static bool linked_to_gid(PACCESS_TOKEN token, uint32_t own, uint32_t gid) {
    TOKEN_GROUPS* tg;
    bool found = false;

    if (own != UID_NOBODY && gid == own)
        return true;

    if (!NT_SUCCESS(SeQueryInformationToken(token, TokenGroups, (void**)&tg)))
        return false;

    for (ULONG i = 0; i < tg->GroupCount && !found; i++) {
        found = !(tg->Groups[i].Attributes & SE_GROUP_USE_FOR_DENY_ONLY) && gid_has_sid(gid, tg->Groups[i].Sid);
    }

    ExFreePool(tg);

    return found;
}

// In Linux only root gives a file away, sets setuid or setgid for somebody else, or makes a device. For a Windows
// program, an enabled SeRestorePrivilege stands for root, and so does "Run as administrator", which may switch it on.
// So root in WSL 2, started by an administrator, still makes files of uid 0. Kernel callers, such as WSL 1, check
// their own rules.
bool linux_root(KPROCESSOR_MODE processor_mode) {
    SECURITY_SUBJECT_CONTEXT subjcont;
    bool admin;

    if (processor_mode == KernelMode || SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_RESTORE_PRIVILEGE), processor_mode))
        return true;

    if (!NT_SUCCESS(capture_caller(&subjcont)))
        return false;

    SeLockSubjectContext(&subjcont);
    admin = SeTokenIsAdmin(SeQuerySubjectContextToken(&subjcont));
    SeUnlockSubjectContext(&subjcont);
    SeReleaseSubjectContext(&subjcont);

    return admin;
}

// Whether the caller may give fcb this owner, group and mode. access is what its handle may do. Like chmod and chown
// in Linux, the file's owner may change the mode and pick one of its own groups. WRITE_DAC also lets a caller change them.
NTSTATUS linux_change_allowed(fcb* fcb, ACCESS_MASK access, KPROCESSOR_MODE processor_mode, uint32_t uid, uint32_t gid, uint32_t mode) {
    uint32_t old = fcb->inode_item.mode, own;
    SECURITY_SUBJECT_CONTEXT subjcont;
    NTSTATUS Status;
    PACCESS_TOKEN token;
    bool allowed, mine;

    if (uid == fcb->inode_item.uid && gid == fcb->inode_item.gid && !((mode ^ old) & 07777))
        return STATUS_SUCCESS;

    if (linux_root(processor_mode))
        return STATUS_SUCCESS;

    Status = capture_caller(&subjcont);
    if (!NT_SUCCESS(Status))
        return Status;

    SeLockSubjectContext(&subjcont);
    token = SeQuerySubjectContextToken(&subjcont);

    own = linked_uid(token);
    mine = own != UID_NOBODY && fcb->inode_item.uid == own;

    allowed = (access & WRITE_DAC || mine) &&
              (uid == fcb->inode_item.uid || (own != UID_NOBODY && uid == own)) &&
              (gid == fcb->inode_item.gid || linked_to_gid(token, own, gid)) &&
              (!(mode & S_ISUID) || (old & S_ISUID && uid == fcb->inode_item.uid) || (own != UID_NOBODY && uid == own)) &&
              (!(mode & S_ISGID) || (old & S_ISGID && gid == fcb->inode_item.gid) || linked_to_gid(token, own, gid));

    SeUnlockSubjectContext(&subjcont);
    SeReleaseSubjectContext(&subjcont);

    return allowed ? STATUS_SUCCESS : STATUS_ACCESS_DENIED;
}

// Whether the caller owns fcb, as Linux asks before a snapshot or a new POSIX ACL: its Linux user, or the owner of its
// Windows permissions. Root owns everything.
bool linux_owner(fcb* fcb, KPROCESSOR_MODE processor_mode) {
    SECURITY_SUBJECT_CONTEXT subjcont;
    PACCESS_TOKEN token;
    PSID owner = NULL;
    BOOLEAN defaulted;
    TOKEN_USER* tu;
    TOKEN_GROUPS* tg;
    uint32_t own;
    bool found = false;

    if (linux_root(processor_mode))
        return true;

    if (!NT_SUCCESS(capture_caller(&subjcont)))
        return false;

    SeLockSubjectContext(&subjcont);
    token = SeQuerySubjectContextToken(&subjcont);

    own = linked_uid(token);
    found = own != UID_NOBODY && fcb->inode_item.uid == own;

    if (!found && fcb->sd && NT_SUCCESS(RtlGetOwnerSecurityDescriptor(fcb->sd, &owner, &defaulted)) && owner) {
        if (NT_SUCCESS(SeQueryInformationToken(token, TokenUser, (void**)&tu))) {
            found = RtlEqualSid(tu->User.Sid, owner);
            ExFreePool(tu);
        }

        // An administrator's files belong to the group Administrators, which may own them.
        if (!found && NT_SUCCESS(SeQueryInformationToken(token, TokenGroups, (void**)&tg))) {
            for (ULONG i = 0; i < tg->GroupCount && !found; i++) {
                found = (tg->Groups[i].Attributes & (SE_GROUP_OWNER | SE_GROUP_ENABLED)) == (SE_GROUP_OWNER | SE_GROUP_ENABLED) &&
                        RtlEqualSid(tg->Groups[i].Sid, owner);
            }

            ExFreePool(tg);
        }
    }

    SeUnlockSubjectContext(&subjcont);
    SeReleaseSubjectContext(&subjcont);

    return found;
}
