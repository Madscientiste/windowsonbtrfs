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

// The three requests of the change journal that the app service asks on each file of a package. They take
// what btrfs already has: each subvolume is a journal, and a file's number grows with its sequence, which
// Linux raises too. No records are kept, so the journal is always empty: its first number is its next.
// Programs that read records ask on the volume or a folder: those still hear that there is no journal.

#include "btrfs_drv.h"

#define USN_EMPTY 0x100000000000000 // above any file's number

#pragma pack(push, 1)
typedef struct {
    uint64_t id;
    int64_t first, next, lowest, max;
    uint64_t max_size, delta;
    uint16_t min_version, max_version;
    uint32_t flags;
    uint64_t range_chunk;
    int64_t range_threshold;
} journal_answer;
#pragma pack(pop)

static int64_t file_usn(fcb* fcb) {
    return (int64_t)(fcb->inode_item.sequence << 3);
}

static struct btrfs_inode_item* written_item(fcb* fcb, file_ref* fileref) {
    if (!fcb->ads)
        return &fcb->inode_item;

    return fileref && fileref->parent ? &fileref->parent->fcb->inode_item : NULL;
}

// The data of a cached write reaches the disk later, but as on NTFS the number changes and the purge marks go
// at the write itself. Once that is done, more writes can take the fast way until the number changes again.
void count_cached_write(fcb* fcb, file_ref* fileref) {
    struct btrfs_inode_item* ii = written_item(fcb, fileref);
    struct _fcb* changed;

    if (!ii || (fcb->write_counted && fcb->write_seq == ii->sequence))
        return;

    if (!fcb->ads)
        purge_kernel_eas(fcb);

    ii->transid = fcb->Vcb->superblock.generation;
    ii->sequence++;
    fcb->write_counted = true;
    fcb->write_seq = ii->sequence;

    changed = fcb->ads ? fileref->parent->fcb : fcb;
    changed->inode_item_changed = true;
    mark_fcb_dirty(changed);
}

// Called with the file's lock held, before each fast write.
bool cached_write_counted(fcb* fcb, ccb* ccb) {
    struct btrfs_inode_item* ii = written_item(fcb, ccb ? ccb->fileref : NULL);

    return ii && fcb->write_counted && fcb->write_seq == ii->sequence;
}

static NTSTATUS query_journal(device_extension* Vcb, fcb* fcb, PIRP Irp) {
    ULONG len = IoGetCurrentIrpStackLocation(Irp)->Parameters.FileSystemControl.OutputBufferLength;
    journal_answer j;

    if (len < offsetof(journal_answer, min_version))
        return STATUS_BUFFER_TOO_SMALL;

    RtlZeroMemory(&j, sizeof(j));
    j.id = usn_journal_id(Vcb, fcb->subvol);
    j.first = j.next = j.lowest = USN_EMPTY;
    j.max = 0x7fffffffffff0000;
    j.max_size = 0x2000000;
    j.delta = 0x800000;
    j.min_version = 2;
    j.max_version = 3;

    // The three versions of the answer are 56, 64 and 80 bytes.
    len = len >= sizeof(j) ? sizeof(j) : len >= offsetof(journal_answer, range_chunk) ? offsetof(journal_answer, range_chunk) :
          offsetof(journal_answer, min_version);

    RtlCopyMemory(Irp->AssociatedIrp.SystemBuffer, &j, len);
    Irp->IoStatus.Information = len;

    return STATUS_SUCCESS;
}

static NTSTATUS file_record(fcb* fcb, file_ref* fileref, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    ULONG outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength, len;
    UNICODE_STRING* name = fileref && fileref->dc ? &fileref->dc->name : NULL;
    struct _fcb* parent = fileref && fileref->parent ? fileref->parent->fcb : fcb;
    USHORT namelen = name ? name->Length : 0, version = 2;
    uint8_t* r;
    void* answer;
    NTSTATUS Status;

    if (IrpSp->Parameters.FileSystemControl.InputBufferLength >= 2 * sizeof(uint16_t)) {
        uint16_t range[2];

        if (!IrpSp->Parameters.FileSystemControl.Type3InputBuffer)
            return STATUS_INVALID_PARAMETER;

        try {
            if (Irp->RequestorMode != KernelMode)
                ProbeForRead(IrpSp->Parameters.FileSystemControl.Type3InputBuffer, sizeof(range), 1);

            RtlCopyMemory(range, IrpSp->Parameters.FileSystemControl.Type3InputBuffer, sizeof(range));
        } except (EXCEPTION_EXECUTE_HANDLER) {
            return GetExceptionCode();
        }

        if (range[0] > 3 || range[1] < 2 || range[0] > range[1])
            return STATUS_INVALID_PARAMETER;

        version = range[1] >= 3 ? 3 : 2;
    }

    len = (version == 3 ? 76 : 60) + namelen;
    len = (len + 7) & ~7;

    if (outlen < len)
        return STATUS_BUFFER_TOO_SMALL;

    Status = answer_start(&len, &answer);
    if (!NT_SUCCESS(Status))
        return Status;

    r = answer;
    *(uint32_t*)r = len;
    *(uint16_t*)(r + 4) = version;

    if (version == 3) {
        *(uint64_t*)(r + 8) = fcb->inode;
        *(uint64_t*)(r + 16) = fcb->subvol->id;
        *(uint64_t*)(r + 24) = parent->inode;
        *(uint64_t*)(r + 32) = parent->subvol->id;
        r += 16;
    } else {
        *(uint64_t*)(r + 8) = make_file_id(fcb->subvol, fcb->inode);
        *(uint64_t*)(r + 16) = make_file_id(parent->subvol, parent->inode);
    }

    *(int64_t*)(r + 24) = file_usn(fcb);
    *(uint64_t*)(r + 32) = unix_time_to_win(&fcb->inode_item.ctime);
    *(uint32_t*)(r + 52) = fcb->atts;
    *(uint16_t*)(r + 56) = namelen;
    *(uint16_t*)(r + 58) = version == 3 ? 76 : 60;

    if (namelen > 0)
        RtlCopyMemory(r + 60, name->Buffer, namelen);

    Irp->IoStatus.Information = len;

    return answer_end(Irp, answer, len, STATUS_SUCCESS);
}

static NTSTATUS close_record(fcb* fcb, PIRP Irp) {
    ULONG len = IoGetCurrentIrpStackLocation(Irp)->Parameters.FileSystemControl.OutputBufferLength;
    int64_t usn = file_usn(fcb);
    void* answer;
    NTSTATUS Status;

    if (len < sizeof(usn))
        return STATUS_BUFFER_TOO_SMALL;

    len = sizeof(usn);

    Status = answer_start(&len, &answer);
    if (!NT_SUCCESS(Status))
        return Status;

    RtlCopyMemory(answer, &usn, sizeof(usn));
    Irp->IoStatus.Information = sizeof(usn);

    // As on NTFS, the next write after a close record changes the number again.
    fcb->write_counted = false;

    return answer_end(Irp, answer, sizeof(usn), STATUS_SUCCESS);
}

NTSTATUS usn_request(PIRP Irp, uint32_t code) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    device_extension* Vcb = IrpSp->DeviceObject->DeviceExtension;
    fcb* fcb = IrpSp->FileObject ? IrpSp->FileObject->FsContext : NULL;
    ccb* ccb = IrpSp->FileObject ? IrpSp->FileObject->FsContext2 : NULL;
    file_ref* fileref;
    NTSTATUS Status;

    if (!fcb || !ccb || fcb == Vcb->volume_fcb || fcb == Vcb->dummy_fcb || !ccb->fileref)
        return STATUS_INVALID_DEVICE_REQUEST;

    fileref = ccb->fileref;

    if (fcb->ads) {
        if (!fileref->parent)
            return STATUS_INVALID_PARAMETER;

        fileref = fileref->parent;
        fcb = fileref->fcb;
    }

    if (code == FSCTL_QUERY_USN_JOURNAL && fcb->type == BTRFS_FT_DIR)
        return STATUS_INVALID_DEVICE_REQUEST;

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    if (code == FSCTL_QUERY_USN_JOURNAL)
        Status = query_journal(Vcb, fcb, Irp);
    else if (code == FSCTL_READ_FILE_USN_DATA)
        Status = file_record(fcb, fileref, Irp);
    else
        Status = close_record(fcb, Irp);

    ExReleaseResourceLite(fcb->Header.Resource);

    return Status;
}
