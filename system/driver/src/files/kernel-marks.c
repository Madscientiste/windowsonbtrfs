/* Copyright (c) the windows-on-btrfs authors
 *
 * This file is part of WinBtrfs.
 *
 * WinBtrfs is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Lesser General Public Licence as published by
 * the Free Software Foundation, either version 3 of the Licence, or
 * (at your option) any later version.
 *
 * WinBtrfs is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Lesser General Public Licence for more details.
 *
 * You should have received a copy of the GNU Lesser General Public Licence
 * along with WinBtrfs.  If not, see <http://www.gnu.org/licenses/>. */

// Kernel marks are extended attributes whose name starts with $KERNEL. Windows trusts them: code integrity
// keeps a file's signing level in $KERNEL.PURGE.ESBCACHE, and the app service a checked file in
// $KERNEL.PURGE.APPXFICACHE. So only the kernel may set one, and a $KERNEL.PURGE. mark goes in the same save as
// a change of the data, as on NTFS.
//
// In memory they sit in fcb->ea_xattr with the other attributes. On the disk they go in trusted.EA, which
// only root can write in Linux. A stamp of the subvolume, the inode and its sequence comes first, so a
// copy, a received subvolume or a change made in Linux drops the purge marks.

#include "btrfs_drv.h"

#define KERNEL_EA_MAGIC 0x6b626f77

typedef struct {
    uint32_t magic;
    uint32_t version;
    uint64_t journal;
    uint64_t inode;
    uint64_t generation;
    uint64_t sequence;
} kernel_ea_stamp;

static bool has_prefix_nocase(const char* name, ULONG len, const char* prefix, ULONG plen) {
    if (len < plen)
        return false;

    for (ULONG i = 0; i < plen; i++) {
        if (RtlUpperChar(name[i]) != prefix[i])
            return false;
    }

    return true;
}

ULONG ea_kind(const char* name, ULONG len) {
    static const char kernel[] = "$KERNEL.", purge[] = "$KERNEL.PURGE.";

    if (has_prefix_nocase(name, len, purge, sizeof(purge) - 1))
        return EA_PURGE;

    if (has_prefix_nocase(name, len, kernel, sizeof(kernel) - 1))
        return EA_KEPT;

    return EA_USER;
}

static ULONG entry_kind(const FILE_FULL_EA_INFORMATION* ea) {
    return ea_kind(ea->EaName, ea->EaNameLength);
}

static ULONG entry_size(const FILE_FULL_EA_INFORMATION* ea) {
    return (ULONG)offsetof(FILE_FULL_EA_INFORMATION, EaName[0]) + ea->EaNameLength + 1 + ea->EaValueLength;
}

static FILE_FULL_EA_INFORMATION* next_entry(const ANSI_STRING* list, FILE_FULL_EA_INFORMATION* ea) {
    if (!ea)
        return list->Length > 0 ? (FILE_FULL_EA_INFORMATION*)list->Buffer : NULL;

    return ea->NextEntryOffset == 0 ? NULL : (FILE_FULL_EA_INFORMATION*)((uint8_t*)ea + ea->NextEntryOffset);
}

static bool list_has(const ANSI_STRING* list, ULONG kinds) {
    for (FILE_FULL_EA_INFORMATION* ea = next_entry(list, NULL); ea; ea = next_entry(list, ea)) {
        if (entry_kind(ea) & kinds)
            return true;
    }

    return false;
}

ULONG ea_size(const ANSI_STRING* list) {
    ULONG len = 0;

    for (FILE_FULL_EA_INFORMATION* ea = next_entry(list, NULL); ea; ea = next_entry(list, ea)) {
        len += 5 + ea->EaNameLength + ea->EaValueLength;
    }

    return len == 0 ? 0 : len + 4;
}

// The entries of a that are of a kind in akeep, then those of b in bkeep. out is new memory, or empty.
NTSTATUS ea_join(ANSI_STRING* out, const ANSI_STRING* a, ULONG akeep, const ANSI_STRING* b, ULONG bkeep) {
    const ANSI_STRING* lists[] = { a, b };
    ULONG keeps[] = { akeep, bkeep };
    FILE_FULL_EA_INFORMATION* last = NULL;
    ULONG size = 0;

    for (unsigned int i = 0; i < 2; i++) {
        if (!lists[i])
            continue;

        for (FILE_FULL_EA_INFORMATION* ea = next_entry(lists[i], NULL); ea; ea = next_entry(lists[i], ea)) {
            if (entry_kind(ea) & keeps[i])
                size = ((size + 3) & ~3) + entry_size(ea);
        }
    }

    out->Buffer = NULL;
    out->Length = out->MaximumLength = 0;

    if (size == 0)
        return STATUS_SUCCESS;

    if (size > 0xffff)
        return STATUS_EA_TOO_LARGE;

    out->Buffer = ExAllocatePoolWithTag(PagedPool, size, ALLOC_TAG);
    if (!out->Buffer)
        return STATUS_INSUFFICIENT_RESOURCES;

    out->Length = out->MaximumLength = (USHORT)size;
    size = 0;

    for (unsigned int i = 0; i < 2; i++) {
        if (!lists[i])
            continue;

        for (FILE_FULL_EA_INFORMATION* ea = next_entry(lists[i], NULL); ea; ea = next_entry(lists[i], ea)) {
            FILE_FULL_EA_INFORMATION* to;

            if (!(entry_kind(ea) & keeps[i]))
                continue;

            size = (size + 3) & ~3;
            to = (FILE_FULL_EA_INFORMATION*)((uint8_t*)out->Buffer + size);

            if (last)
                last->NextEntryOffset = (ULONG)((uint8_t*)to - (uint8_t*)last);

            RtlCopyMemory(to, ea, entry_size(ea));
            to->NextEntryOffset = 0;
            last = to;
            size += entry_size(ea);
        }
    }

    return STATUS_SUCCESS;
}

void ea_replace(fcb* fcb, ANSI_STRING* list) {
    if (fcb->ea_xattr.Buffer)
        ExFreePool(fcb->ea_xattr.Buffer);

    fcb->ea_xattr = *list;
    fcb->ealen = ea_size(list);
}

// The caller holds the fcb exclusive. Works in place, so a paging write needs no memory.
void purge_kernel_eas(fcb* fcb) {
    uint8_t* buf = (uint8_t*)fcb->ea_xattr.Buffer;
    FILE_FULL_EA_INFORMATION* last = NULL;
    ULONG at = 0, to = 0;

    if (!list_has(&fcb->ea_xattr, EA_PURGE))
        return;

    while (true) {
        FILE_FULL_EA_INFORMATION* ea = (FILE_FULL_EA_INFORMATION*)(buf + at);
        ULONG next = ea->NextEntryOffset, size = entry_size(ea);

        if (entry_kind(ea) != EA_PURGE) {
            if (last) {
                to = (to + 3) & ~3;
                last->NextEntryOffset = (ULONG)(buf + to - (uint8_t*)last);
            }

            RtlMoveMemory(buf + to, ea, size);
            last = (FILE_FULL_EA_INFORMATION*)(buf + to);
            last->NextEntryOffset = 0;
            to += size;
        }

        if (next == 0)
            break;

        at += next;
    }

    if (!last) {
        ExFreePool(fcb->ea_xattr.Buffer);
        fcb->ea_xattr.Buffer = NULL;
        to = 0;
    }

    fcb->ea_xattr.Length = (USHORT)to;
    if (!last)
        fcb->ea_xattr.MaximumLength = 0;

    fcb->ealen = ea_size(&fcb->ea_xattr);
    fcb->ea_changed = true;
}

// A journal for each subvolume. A snapshot or a received copy has its own uuid, so a new journal.
uint64_t usn_journal_id(device_extension* Vcb, root* r) {
    uint64_t id, half[2];

    RtlCopyMemory(half, r->root_item.uuid, sizeof(half));
    id = half[0] ^ half[1];

    if (id == 0) {
        RtlCopyMemory(half, Vcb->superblock.fsid, sizeof(half));
        id = (half[0] ^ half[1]) + r->id;
    }

    return id == 0 ? 1 : id;
}

// Data written in place can reach the disk before the save that drops a mark.
static bool marks_can_persist(fcb* fcb) {
    return !(fcb->inode_item.flags & BTRFS_INODE_NODATACOW);
}

static bool stamp_matches(fcb* fcb, const kernel_ea_stamp* stamp) {
    return stamp->magic == KERNEL_EA_MAGIC && stamp->version == 1 && stamp->journal == usn_journal_id(fcb->Vcb, fcb->subvol) &&
           stamp->inode == fcb->inode && stamp->generation == fcb->inode_item.generation &&
           stamp->sequence == fcb->inode_item.sequence;
}

// On load, the value of user.EA. Kernel marks found there came from Linux, so they go.
NTSTATUS load_user_eas(fcb* fcb, const uint8_t* data, USHORT len) {
    ANSI_STRING list, joined;
    NTSTATUS Status;

    list.Buffer = (char*)data;
    list.Length = list.MaximumLength = len;

    Status = ea_join(&joined, &list, EA_USER, &fcb->ea_xattr, EA_KEPT | EA_PURGE);
    if (!NT_SUCCESS(Status))
        return Status;

    ea_replace(fcb, &joined);

    return STATUS_SUCCESS;
}

// On load, the value of trusted.EA. The purge marks stay only if the stamp still fits the inode.
NTSTATUS load_kernel_eas(fcb* fcb, const uint8_t* data, USHORT len) {
    ANSI_STRING list, joined;
    ULONG offset;
    NTSTATUS Status;
    bool stale;

    fcb->kernel_ea_on_disk = true;
    fcb->kernel_ea_seq = fcb->inode_item.sequence;

    if (len <= sizeof(kernel_ea_stamp))
        return STATUS_SUCCESS;

    list.Buffer = (char*)data + sizeof(kernel_ea_stamp);
    list.Length = list.MaximumLength = len - sizeof(kernel_ea_stamp);

    if (!NT_SUCCESS(IoCheckEaBufferValidity((FILE_FULL_EA_INFORMATION*)list.Buffer, list.Length, &offset))) {
        WARN("trusted.EA of inode %I64x is not valid\n", fcb->inode);
        return STATUS_SUCCESS;
    }

    stale = !stamp_matches(fcb, (const kernel_ea_stamp*)data) || !marks_can_persist(fcb);

    // The next save writes the marks that are left.
    if (stale)
        fcb->kernel_ea_seq = ~(uint64_t)0;

    Status = ea_join(&joined, &fcb->ea_xattr, EA_USER, &list, stale ? EA_KEPT : EA_KEPT | EA_PURGE);
    if (!NT_SUCCESS(Status))
        return Status;

    ea_replace(fcb, &joined);

    return STATUS_SUCCESS;
}

bool kernel_eas_need_save(fcb* fcb) {
    return fcb->ea_changed || (fcb->kernel_ea_on_disk && fcb->kernel_ea_seq != fcb->inode_item.sequence);
}

// The values of user.EA and trusted.EA as they go to the disk. *user may point into fcb->ea_xattr, and
// *own_user then says false. *kernel is new memory, or empty.
NTSTATUS split_kernel_eas(fcb* fcb, ANSI_STRING* user, bool* own_user, ANSI_STRING* kernel) {
    ANSI_STRING marks;
    NTSTATUS Status;
    ULONG max = fcb->Vcb->superblock.nodesize - sizeof(struct btrfs_header) - sizeof(struct btrfs_item) -
                sizeof(struct btrfs_dir_item) - (sizeof(EA_KERNEL) - 1);

    kernel->Buffer = NULL;
    kernel->Length = kernel->MaximumLength = 0;

    if (!list_has(&fcb->ea_xattr, EA_KEPT | EA_PURGE)) {
        *user = fcb->ea_xattr;
        *own_user = false;
        return STATUS_SUCCESS;
    }

    Status = ea_join(user, &fcb->ea_xattr, EA_USER, NULL, 0);
    if (!NT_SUCCESS(Status))
        return Status;

    *own_user = true;

    Status = ea_join(&marks, &fcb->ea_xattr, marks_can_persist(fcb) ? EA_KEPT | EA_PURGE : EA_KEPT, NULL, 0);
    if (!NT_SUCCESS(Status))
        goto fail;

    if (marks.Length == 0)
        return STATUS_SUCCESS;

    if (sizeof(kernel_ea_stamp) + marks.Length > max) {
        WARN("marks of inode %I64x are too large to save\n", fcb->inode);
        ExFreePool(marks.Buffer);
        return STATUS_SUCCESS;
    }

    kernel->Length = kernel->MaximumLength = (USHORT)(sizeof(kernel_ea_stamp) + marks.Length);
    kernel->Buffer = ExAllocatePoolWithTag(PagedPool, kernel->Length, ALLOC_TAG);
    if (!kernel->Buffer) {
        ExFreePool(marks.Buffer);
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto fail;
    }

    kernel_ea_stamp* stamp = (kernel_ea_stamp*)kernel->Buffer;
    stamp->magic = KERNEL_EA_MAGIC;
    stamp->version = 1;
    stamp->journal = usn_journal_id(fcb->Vcb, fcb->subvol);
    stamp->inode = fcb->inode;
    stamp->generation = fcb->inode_item.generation;
    stamp->sequence = fcb->inode_item.sequence;
    RtlCopyMemory(kernel->Buffer + sizeof(kernel_ea_stamp), marks.Buffer, marks.Length);
    ExFreePool(marks.Buffer);

    return STATUS_SUCCESS;

fail:
    if (user->Buffer)
        ExFreePool(user->Buffer);

    return Status;
}
