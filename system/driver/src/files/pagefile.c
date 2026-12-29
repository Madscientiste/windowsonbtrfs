/* Page files.
 *
 * Windows reads and writes a page file while other threads, a save included, hold locks and wait
 * for that very memory. So paging takes no lock of the file system and never changes the file: all
 * the space is there from the start, and a map that stays in memory says where it is. */

#include "btrfs_drv.h"

typedef struct {
    uint64_t offset;
    uint64_t address;
    uint64_t length;
} page_map_entry;

typedef struct _page_map {
    ULONG count;
    page_map_entry entries[1];
} page_map;

struct _page_file {
    ERESOURCE lock; // shared for as long as a read or write takes, exclusive to change the map
    PMDL mdl;       // keeps the fcb in memory
    page_map* map;
};

static bool good_for_paging(fcb* fcb, extent* ext) {
    struct btrfs_file_extent_item* ed = &ext->extent_data;

    return (ed->type == BTRFS_FILE_EXTENT_REG || ed->type == BTRFS_FILE_EXTENT_PREALLOC) && ed->disk_num_bytes != 0 &&
           ed->compression == BTRFS_COMPRESS_NONE && !ext->csum &&
           fcb->inode_item.flags & BTRFS_INODE_NODATACOW && fcb->inode_item.flags & BTRFS_INODE_NODATASUM;
}

// Gives the whole file space of its own. What was in the other parts is lost: nobody needs an old page file.
NTSTATUS prepare_page_file(fcb* fcb, PIRP Irp, LIST_ENTRY* rollback) {
    NTSTATUS Status;
    device_extension* Vcb = fcb->Vcb;
    uint64_t end = sector_align(fcb->inode_item.size, Vcb->superblock.sectorsize), pos = 0;
    uint64_t flags = BTRFS_INODE_NODATACOW | BTRFS_INODE_NODATASUM | BTRFS_INODE_NOCOMPRESS;
    bool changed = false;

    for (LIST_ENTRY* le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);
        struct btrfs_file_extent_item* ed = &ext->extent_data;

        if (ext->ignore)
            continue;

        if (!good_for_paging(fcb, ext)) {
            uint64_t len = ed->type == BTRFS_FILE_EXTENT_INLINE ? end : ed->num_bytes;

            Status = excise_extents(Vcb, fcb, ext->offset, ext->offset + len, Irp, rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("excise_extents returned %08lx\n", Status);
                return Status;
            }

            changed = true;
        } else if (ed->type == BTRFS_FILE_EXTENT_PREALLOC) {
            ed->type = BTRFS_FILE_EXTENT_REG;
            changed = true;
        }
    }

    if ((fcb->inode_item.flags & (flags | BTRFS_INODE_COMPRESS)) != flags) {
        fcb->inode_item.flags = (fcb->inode_item.flags | flags) & ~BTRFS_INODE_COMPRESS;
        fcb->inode_item_changed = true;
        changed = true;
    }

    for (LIST_ENTRY* le = fcb->extents.Flink; pos < end; le = le->Flink) {
        extent* ext = le == &fcb->extents ? NULL : CONTAINING_RECORD(le, extent, list_entry);
        uint64_t next = ext ? min(ext->offset, end) : end;

        if (ext && ext->ignore)
            continue;

        if (next > pos) {
            Status = insert_prealloc_extent(fcb, pos, next - pos, rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("insert_prealloc_extent returned %08lx\n", Status);
                return Status;
            }

            changed = true;
        }

        if (!ext)
            break;

        pos = ext->offset + ext->extent_data.num_bytes;
    }

    if (changed) {
        fcb->extents_changed = true;
        fcb->rewrite_extents = true;
        mark_fcb_dirty(fcb);
    }

    return STATUS_SUCCESS;
}

static NTSTATUS create_page_file(fcb* fcb) {
    NTSTATUS Status = STATUS_SUCCESS;
    struct _page_file* pf = ExAllocatePoolWithTag(NonPagedPool, sizeof(struct _page_file), ALLOC_TAG);

    if (!pf)
        return STATUS_INSUFFICIENT_RESOURCES;

    pf->map = NULL;
    pf->mdl = IoAllocateMdl(fcb, sizeof(*fcb), false, false, NULL);
    if (!pf->mdl) {
        ExFreePool(pf);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    try {
        MmProbeAndLockPages(pf->mdl, KernelMode, IoWriteAccess);
    } except (EXCEPTION_EXECUTE_HANDLER) {
        Status = GetExceptionCode();
    }

    if (!NT_SUCCESS(Status)) {
        IoFreeMdl(pf->mdl);
        ExFreePool(pf);
        return Status;
    }

    ExInitializeResourceLite(&pf->lock);
    fcb->nonpaged->page_file = pf;

    return STATUS_SUCCESS;
}

// The caller has the file's lock, and calls this after each change of size.
NTSTATUS update_page_map(fcb* fcb) {
    NTSTATUS Status;
    device_extension* Vcb = fcb->Vcb;
    uint64_t end = sector_align(fcb->inode_item.size, Vcb->superblock.sectorsize), pos = 0;
    ULONG max = 0;
    page_map *map, *old;

    for (LIST_ENTRY* le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        if (!CONTAINING_RECORD(le, extent, list_entry)->ignore)
            max++;
    }

    map = ExAllocatePoolWithTag(NonPagedPool, offsetof(page_map, entries) + max * sizeof(page_map_entry), ALLOC_TAG);
    if (!map) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    map->count = 0;

    for (LIST_ENTRY* le = fcb->extents.Flink; le != &fcb->extents && pos < end; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);
        page_map_entry* entry = &map->entries[map->count];
        chunk* c;

        if (ext->ignore)
            continue;

        if (ext->offset != pos || ext->extent_data.type != BTRFS_FILE_EXTENT_REG || !good_for_paging(fcb, ext))
            break;

        entry->offset = pos;
        entry->address = ext->extent_data.disk_bytenr + ext->extent_data.offset;
        entry->length = ext->extent_data.num_bytes;
        pos += entry->length;
        map->count++;

        // A balance would move the data and leave the map behind.
        c = get_chunk_from_address(Vcb, entry->address);
        if (!c || c->reloc)
            break;

        c->page_file = true;
    }

    if (pos < end) {
        ERR("page file has no usable space at %I64x\n", pos);
        ExFreePool(map);
        return STATUS_INTERNAL_ERROR;
    }

    if (!fcb->nonpaged->page_file) {
        Status = create_page_file(fcb);
        if (!NT_SUCCESS(Status)) {
            ERR("create_page_file returned %08lx\n", Status);
            ExFreePool(map);
            return Status;
        }
    }

    ExAcquireResourceExclusiveLite(&fcb->nonpaged->page_file->lock, true);
    old = fcb->nonpaged->page_file->map;
    fcb->nonpaged->page_file->map = map;
    ExReleaseResourceLite(&fcb->nonpaged->page_file->lock);

    if (old)
        ExFreePool(old);

    return STATUS_SUCCESS;
}

void free_page_file(fcb* fcb) {
    struct _page_file* pf = fcb->nonpaged->page_file;

    if (!pf)
        return;

    fcb->nonpaged->page_file = NULL;

    MmUnlockPages(pf->mdl);
    IoFreeMdl(pf->mdl);
    ExDeleteResourceLite(&pf->lock);

    if (pf->map)
        ExFreePool(pf->map);

    ExFreePool(pf);
}

static page_map_entry* find_entry(page_map* map, uint64_t offset) {
    ULONG low = 0, high = map->count;

    while (low < high) {
        ULONG mid = low + (high - low) / 2;
        page_map_entry* entry = &map->entries[mid];

        if (offset < entry->offset)
            high = mid;
        else if (offset >= entry->offset + entry->length)
            low = mid + 1;
        else
            return entry;
    }

    return NULL;
}

// Returns false if this isn't paging on a page file.
bool page_file_io(device_extension* Vcb, PIRP Irp, bool write, NTSTATUS* pStatus) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    fcb* fcb = IrpSp->FileObject->FsContext;
    struct _page_file* pf;
    NTSTATUS Status = STATUS_SUCCESS;
    uint64_t offset = write ? IrpSp->Parameters.Write.ByteOffset.QuadPart : IrpSp->Parameters.Read.ByteOffset.QuadPart;
    ULONG length = write ? IrpSp->Parameters.Write.Length : IrpSp->Parameters.Read.Length, done = 0;
    uint8_t* data;

    if (!(Irp->Flags & IRP_PAGING_IO) || !Irp->MdlAddress || !(fcb->Header.Flags2 & FSRTL_FLAG2_IS_PAGING_FILE) ||
        !fcb->nonpaged->page_file || (offset | length) & (Vcb->superblock.sectorsize - 1))
        return false;

    pf = fcb->nonpaged->page_file;

    data = map_user_buffer(Irp, HighPagePriority);
    if (!data) {
        *pStatus = STATUS_INSUFFICIENT_RESOURCES;
        return true;
    }

    ExAcquireResourceSharedLite(&pf->lock, true);

    while (done < length) {
        page_map_entry* entry = find_entry(pf->map, offset + done);
        uint64_t address;
        ULONG part;

        if (!entry) {
            if (done == 0)
                Status = STATUS_END_OF_FILE;

            break;
        }

        address = entry->address + offset + done - entry->offset;
        part = (ULONG)min(length - done, entry->offset + entry->length - offset - done);

        if (write)
            Status = write_data_complete(Vcb, address, data + done, part, Irp, NULL, true, done, HighPagePriority);
        else
            Status = read_data(Vcb, address, part, NULL, false, data + done, NULL, NULL, Irp, 0, true, HighPagePriority);

        if (!NT_SUCCESS(Status)) {
            ERR("paging failed with %08lx\n", Status);
            break;
        }

        done += part;
    }

    ExReleaseResourceLite(&pf->lock);

    Irp->IoStatus.Information = NT_SUCCESS(Status) ? done : 0;
    *pStatus = Status;

    return true;
}

// SPDX-License-Identifier: LGPL-3.0-or-later
