/* Copyright (c) Mark Harmstone 2016-17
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

#include "btrfs_drv.h"
#include "btrfsioctl.h"
#include "disk/checksums/crc32c.h"
#include <ntddstor.h>
#include <ntdddisk.h>
#include <sys/stat.h>

#ifndef FSCTL_CSV_CONTROL
#define FSCTL_CSV_CONTROL CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 181, METHOD_BUFFERED, FILE_ANY_ACCESS)
#endif

#ifndef FSCTL_QUERY_VOLUME_CONTAINER_STATE
#define FSCTL_QUERY_VOLUME_CONTAINER_STATE CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 228, METHOD_BUFFERED, FILE_ANY_ACCESS)
#endif

#ifndef FSCTL_SET_PURGE_FAILURE_MODE
#define FSCTL_SET_PURGE_FAILURE_MODE CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 156, METHOD_BUFFERED, FILE_ANY_ACCESS)
#endif

#ifndef SET_PURGE_FAILURE_MODE_ENABLED
#define SET_PURGE_FAILURE_MODE_ENABLED 1
#define SET_PURGE_FAILURE_MODE_DISABLED 2
#endif

#define DOTDOT ".."

#define SEF_AVOID_PRIVILEGE_CHECK 0x08 // on MSDN but not in any header files(?)

#define SEF_DACL_AUTO_INHERIT 0x01
#define SEF_SACL_AUTO_INHERIT 0x02

extern LIST_ENTRY VcbList;
extern ERESOURCE global_loading_lock;
extern PDRIVER_OBJECT drvobj;
extern tFsRtlCheckLockForOplockRequest fFsRtlCheckLockForOplockRequest;
extern tFsRtlAreThereCurrentOrInProgressFileLocks fFsRtlAreThereCurrentOrInProgressFileLocks;

static void mark_subvol_dirty(device_extension* Vcb, root* r);

// Clang only catches a fault inside a call from a __try block, and a short memcpy is no call.
__attribute__((noinline)) void copy_guarded(void* to, const void* from, SIZE_T len) {
    RtlCopyMemory(to, from, len);
}

// A program's own pointer can point anywhere, and its memory can go away while we read it. probe is true for such a
// pointer from a program, and false for a buffer that Windows made for us.
NTSTATUS capture_buffer(PIRP Irp, const void* from, ULONG len, bool probe, void** out) {
    void* buf;

    if (!from || len == 0)
        return STATUS_INVALID_PARAMETER;

    buf = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
    if (!buf)
        return STATUS_INSUFFICIENT_RESOURCES;

    try {
        if (probe && Irp->RequestorMode != KernelMode)
            ProbeForRead((void*)from, len, 1);

        copy_guarded(buf, from, len);
    } except (EXCEPTION_EXECUTE_HANDLER) {
        ExFreePool(buf);
        return GetExceptionCode();
    }

    *out = buf;

    return STATUS_SUCCESS;
}

// For a request whose buffer is the program's own memory: locks it, so that writing there can't fault. Windows unlocks
// it when the request completes. map_user_buffer then gives an address of the kernel.
NTSTATUS lock_user_buffer(PIRP Irp, ULONG len, LOCK_OPERATION op) {
    PMDL mdl;

    if (Irp->MdlAddress || !Irp->UserBuffer || len == 0)
        return STATUS_SUCCESS;

    mdl = IoAllocateMdl(Irp->UserBuffer, len, false, false, Irp);
    if (!mdl)
        return STATUS_INSUFFICIENT_RESOURCES;

    try {
        MmProbeAndLockPages(mdl, Irp->RequestorMode, op);
    } except (EXCEPTION_EXECUTE_HANDLER) {
        IoFreeMdl(mdl);
        Irp->MdlAddress = NULL;
        return GetExceptionCode();
    }

    return STATUS_SUCCESS;
}

NTSTATUS return_buffer(PIRP Irp, void* to, const void* from, ULONG len, bool probe) {
    if (len == 0)
        return STATUS_SUCCESS;

    if (!to)
        return STATUS_INVALID_PARAMETER;

    try {
        if (probe && Irp->RequestorMode != KernelMode)
            ProbeForWrite(to, len, 1);

        copy_guarded(to, from, len);
    } except (EXCEPTION_EXECUTE_HANDLER) {
        return GetExceptionCode();
    }

    return STATUS_SUCCESS;
}

// Some answers are built in place and read back while they grow, and the program can change its own buffer meanwhile.
// So every answer of a btrfs request is built in pool memory, and copied out once.
#define ANSWER_MAX 0x100000

NTSTATUS answer_start(ULONG* len, void** buf) {
    *buf = NULL;
    *len = min(*len, ANSWER_MAX);

    if (*len == 0)
        return STATUS_SUCCESS;

    *buf = ExAllocatePoolWithTag(PagedPool, *len, ALLOC_TAG);
    if (!*buf)
        return STATUS_INSUFFICIENT_RESOURCES;

    RtlZeroMemory(*buf, *len);

    return STATUS_SUCCESS;
}

NTSTATUS answer_end(PIRP Irp, void* buf, ULONG len, NTSTATUS Status) {
    if (!buf)
        return Status;

    if (!NT_ERROR(Status) && len > 0) {
        void* to = map_user_buffer(Irp, NormalPagePriority);
        NTSTATUS Status2 = to ? return_buffer(Irp, to, buf, len, !Irp->MdlAddress) : STATUS_INSUFFICIENT_RESOURCES;

        if (!NT_SUCCESS(Status2))
            Status = Status2;
    }

    ExFreePool(buf);

    return Status;
}

static NTSTATUS get_file_ids(PFILE_OBJECT FileObject, void* data, ULONG length) {
    btrfs_get_file_ids* bgfi;
    fcb* fcb;

    if (length < sizeof(btrfs_get_file_ids))
        return STATUS_BUFFER_OVERFLOW;

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb)
        return STATUS_INVALID_PARAMETER;

    bgfi = data;

    bgfi->subvol = fcb->subvol->id;
    bgfi->inode = fcb->inode;
    bgfi->top = fcb->Vcb->root_fileref->fcb == fcb ? true : false;

    return STATUS_SUCCESS;
}

static void get_uuid(uint8_t* uuid) {
    LARGE_INTEGER seed;
    uint8_t i;

    seed = KeQueryPerformanceCounter(NULL);

    for (i = 0; i < 16; i+=2) {
        ULONG rand = RtlRandomEx(&seed.LowPart);

        uuid[i] = (rand & 0xff00) >> 8;
        uuid[i + 1] = rand & 0xff;
    }
}

static NTSTATUS snapshot_tree_copy(device_extension* Vcb, uint64_t addr, root* subvol,
                                   uint64_t* newaddr, PIRP Irp) {
    uint8_t* buf;
    NTSTATUS Status;
    write_data_context wtc;
    LIST_ENTRY* le;
    tree t;
    struct btrfs_header* th;
    chunk* c;

    buf = ExAllocatePoolWithTag(NonPagedPool, Vcb->superblock.nodesize, ALLOC_TAG);
    if (!buf) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    wtc.parity1 = wtc.parity2 = wtc.scratch = NULL;
    wtc.mdl = wtc.parity1_mdl = wtc.parity2_mdl = NULL;

    Status = read_data(Vcb, addr, Vcb->superblock.nodesize, NULL, true, buf, NULL, NULL, Irp, 0, false, NormalPagePriority);
    if (!NT_SUCCESS(Status)) {
        ERR("read_data returned %08lx\n", Status);
        goto end;
    }

    th = (struct btrfs_header*)buf;

    RtlZeroMemory(&t, sizeof(tree));
    t.root = subvol;
    t.header.level = th->level;
    t.header.owner = t.root->id;

    Status = get_tree_new_address(Vcb, &t, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("get_tree_new_address returned %08lx\n", Status);
        goto end;
    }

    if (!t.has_new_address) {
        ERR("tree new address not set\n");
        Status = STATUS_INTERNAL_ERROR;
        goto end;
    }

    c = get_chunk_from_address(Vcb, t.new_address);

    if (c)
        c->used += Vcb->superblock.nodesize;
    else {
        ERR("could not find chunk for address %I64x\n", t.new_address);
        Status = STATUS_INTERNAL_ERROR;
        goto end;
    }

    th->bytenr = t.new_address;
    th->owner = subvol->id;
    th->generation = Vcb->superblock.generation;
    memcpy(th->fsid, Vcb->superblock.metadata_uuid, BTRFS_UUID_SIZE);

    if (th->level == 0) {
        uint32_t i;
        struct btrfs_item* ln = (struct btrfs_item*)&th[1];

        for (i = 0; i < th->nritems; i++) {
            if (ln[i].key.type == BTRFS_EXTENT_DATA_KEY && ln[i].size >= offsetof(struct btrfs_file_extent_item, disk_bytenr) && ln[i].offset + ln[i].size <= Vcb->superblock.nodesize - sizeof(struct btrfs_header)) {
                struct btrfs_file_extent_item* ed = (struct btrfs_file_extent_item*)(((uint8_t*)&th[1]) + ln[i].offset);

                if ((ed->type == BTRFS_FILE_EXTENT_REG || ed->type == BTRFS_FILE_EXTENT_PREALLOC) && ln[i].size >= sizeof(struct btrfs_file_extent_item)) {
                    if (ed->disk_num_bytes != 0) { // not sparse
                        Status = increase_extent_refcount_data(Vcb, ed->disk_bytenr, ed->disk_num_bytes, subvol->id, ln[i].key.objectid, ln[i].key.offset - ed->offset, 1, Irp);

                        if (!NT_SUCCESS(Status)) {
                            ERR("increase_extent_refcount_data returned %08lx\n", Status);
                            goto end;
                        }
                    }
                }
            }
        }
    } else {
        uint32_t i;
        struct btrfs_key_ptr* in = (struct btrfs_key_ptr*)&th[1];

        for (i = 0; i < th->nritems; i++) {
            Status = increase_extent_refcount_tree(Vcb, in[i].blockptr, subvol->id,
                                                   NULL, th->level - 1, Irp);
            if (!NT_SUCCESS(Status)) {
                ERR("increase_extent_refcount_tree returned %08lx\n", Status);
                goto end;
            }
        }
    }

    calc_tree_checksum(Vcb, th);

    KeInitializeEvent(&wtc.Event, NotificationEvent, false);
    InitializeListHead(&wtc.stripes);
    wtc.stripes_left = 0;

    Status = write_data(Vcb, t.new_address, buf, Vcb->superblock.nodesize, &wtc, NULL, NULL, false, 0, NormalPagePriority);
    if (!NT_SUCCESS(Status)) {
        ERR("write_data returned %08lx\n", Status);
        goto end;
    }

    if (wtc.stripes.Flink != &wtc.stripes) {
        bool need_wait = false;

        begin_disk_write();

        // launch writes and wait
        le = wtc.stripes.Flink;
        while (le != &wtc.stripes) {
            write_data_stripe* stripe = CONTAINING_RECORD(le, write_data_stripe, list_entry);

            if (stripe->status != WriteDataStatus_Ignore) {
                need_wait = true;
                IoCallDriver(stripe->device->devobj, stripe->Irp);
            }

            le = le->Flink;
        }

        if (need_wait)
            KeWaitForSingleObject(&wtc.Event, Executive, KernelMode, false, NULL);

        end_disk_write();

        le = wtc.stripes.Flink;
        while (le != &wtc.stripes) {
            write_data_stripe* stripe = CONTAINING_RECORD(le, write_data_stripe, list_entry);

            if (stripe->status != WriteDataStatus_Ignore && !NT_SUCCESS(stripe->iosb.Status)) {
                Status = stripe->iosb.Status;
                log_device_error(Vcb, stripe->device, BTRFS_DEV_STAT_WRITE_ERRS);
                break;
            }

            le = le->Flink;
        }

        free_write_data_stripes(&wtc);
        buf = NULL;
    }

    if (NT_SUCCESS(Status))
        *newaddr = t.new_address;

end:

    if (buf)
        ExFreePool(buf);

    return Status;
}

void flush_subvol_fcbs(root* subvol) {
    LIST_ENTRY* le = subvol->fcbs.Flink;

    if (IsListEmpty(&subvol->fcbs))
        return;

    while (le != &subvol->fcbs) {
        struct _fcb* fcb = CONTAINING_RECORD(le, struct _fcb, list_entry);
        IO_STATUS_BLOCK iosb;

        if (fcb->type != BTRFS_FT_DIR && !fcb->deleted)
            CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

        le = le->Flink;
    }
}

// Makes a new root with the same contents as subvol. The caller gives it a name, and saves the volume.
static NTSTATUS copy_subvol(device_extension* Vcb, root* subvol, bool readonly, root** newroot, PIRP Irp) {
    NTSTATUS Status;
    root* r;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    uint64_t id, address, *root_num;
    LARGE_INTEGER time;
    struct btrfs_timespec now;

    id = InterlockedIncrement64(&Vcb->root_root->lastinode);
    Status = create_root(Vcb, id, &r, true, Vcb->superblock.generation, Irp);

    if (!NT_SUCCESS(Status)) {
        ERR("create_root returned %08lx\n", Status);
        return Status;
    }

    r->lastinode = subvol->lastinode;
    r->first_new_inode = r->lastinode + 1;

    if (!Vcb->uuid_root) {
        root* uuid_root;

        TRACE("uuid root doesn't exist, creating it\n");

        Status = create_root(Vcb, BTRFS_UUID_TREE_OBJECTID, &uuid_root, false, 0, Irp);

        if (!NT_SUCCESS(Status)) {
            ERR("create_root returned %08lx\n", Status);
            return Status;
        }

        Vcb->uuid_root = uuid_root;
    }

    root_num = ExAllocatePoolWithTag(PagedPool, sizeof(uint64_t), ALLOC_TAG);
    if (!root_num) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    tp.tree = NULL;

    do {
        get_uuid(r->root_item.uuid);

        RtlCopyMemory(&searchkey.objectid, &r->root_item.uuid[0], sizeof(uint64_t));
        searchkey.type = BTRFS_UUID_KEY_SUBVOL;
        RtlCopyMemory(&searchkey.offset, &r->root_item.uuid[sizeof(uint64_t)],
                      sizeof(uint64_t));

        Status = find_item(Vcb, Vcb->uuid_root, &tp, &searchkey, false, Irp);
    } while (NT_SUCCESS(Status) && !keycmp(searchkey, tp.item->key));

    *root_num = r->id;

    Status = insert_tree_item(Vcb, Vcb->uuid_root, searchkey.objectid, searchkey.type, searchkey.offset, root_num, sizeof(uint64_t), NULL, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("insert_tree_item returned %08lx\n", Status);
        ExFreePool(root_num);
        return Status;
    }

    searchkey.objectid = r->id;
    searchkey.type = BTRFS_ROOT_ITEM_KEY;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(Vcb, Vcb->root_root, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("error - find_item returned %08lx\n", Status);
        return Status;
    }

    Status = snapshot_tree_copy(Vcb, subvol->root_item.bytenr, r, &address, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("snapshot_tree_copy returned %08lx\n", Status);
        return Status;
    }

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    r->root_item.inode.generation = 1;
    r->root_item.inode.size = 3;
    r->root_item.inode.nbytes = subvol->root_item.inode.nbytes;
    r->root_item.inode.nlink = 1;
    r->root_item.inode.mode = __S_IFDIR | S_IRUSR | S_IWUSR | S_IXUSR | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH; // 40755
    r->root_item.inode.flags = BTRFS_INODE_ROOT_ITEM_INIT;
    r->root_item.generation = Vcb->superblock.generation;
    r->root_item.root_dirid = subvol->root_item.root_dirid;
    r->root_item.bytenr = address;
    r->root_item.bytes_used = subvol->root_item.bytes_used;
    r->root_item.last_snapshot = Vcb->superblock.generation;
    r->root_item.level = subvol->root_item.level;
    r->root_item.generation_v2 = Vcb->superblock.generation;
    memcpy(r->root_item.parent_uuid, subvol->root_item.uuid, BTRFS_UUID_SIZE);
    r->root_item.ctransid = subvol->root_item.ctransid;
    r->root_item.otransid = Vcb->superblock.generation;
    r->root_item.ctime = subvol->root_item.ctime;
    r->root_item.otime = now;

    if (readonly)
        r->root_item.flags |= BTRFS_ROOT_SUBVOL_RDONLY;

    r->treeholder.address = address;

    // FIXME - do we need to copy over the send and receive fields too?

    if (tp.item->key.objectid != searchkey.objectid || tp.item->key.type != searchkey.type) {
        ERR("error - could not find ROOT_ITEM for subvol %I64x\n", r->id);
        return STATUS_INTERNAL_ERROR;
    }

    RtlCopyMemory(tp.item->data, &r->root_item, sizeof(struct btrfs_root_item));

    // update ROOT_ITEM of original subvol

    subvol->root_item.last_snapshot = Vcb->superblock.generation;

    mark_subvol_dirty(Vcb, subvol);

    *newroot = r;

    return STATUS_SUCCESS;
}

// changed says whether the trees in memory changed. After that, a failure leaves them half done.
static NTSTATUS do_create_snapshot(device_extension* Vcb, PFILE_OBJECT parent, fcb* subvol_fcb, PANSI_STRING utf8, PUNICODE_STRING name, bool readonly,
                                   bool* changed, PIRP Irp) {
    NTSTATUS Status;
    root *r, *subvol = subvol_fcb->subvol;
    struct btrfs_timespec now;
    fcb* fcb = parent->FsContext;
    ccb* ccb = parent->FsContext2;
    LIST_ENTRY* le;
    file_ref *fileref, *fr;
    dir_child* dc = NULL;

    if (!ccb) {
        ERR("error - ccb was NULL\n");
        return STATUS_INTERNAL_ERROR;
    }

    if (!(ccb->access & FILE_ADD_SUBDIRECTORY)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    fileref = ccb->fileref;

    if (fileref->fcb == Vcb->dummy_fcb)
        return STATUS_ACCESS_DENIED;

    // flush open files on this subvol

    flush_subvol_fcbs(subvol);

    // flush metadata

    if (Vcb->need_write)
        Status = do_write(Vcb, Irp);
    else
        Status = STATUS_SUCCESS;

    free_trees(Vcb);

    if (!NT_SUCCESS(Status)) {
        ERR("do_write returned %08lx\n", Status);
        return Status;
    }

    *changed = true;

    Status = copy_subvol(Vcb, subvol, readonly, &r, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    now = r->root_item.otime;

    // create fileref for entry in other subvolume

    fr = create_fileref(Vcb);
    if (!fr) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    Status = open_fcb(Vcb, r, r->root_item.root_dirid, BTRFS_FT_DIR, utf8, false, fcb, &fr->fcb, PagedPool, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("open_fcb returned %08lx\n", Status);
        free_fileref(fr);
        return Status;
    }

    Status = add_dir_child(fileref->fcb, r->id, true, utf8, name, BTRFS_FT_DIR,
                           &dc, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("add_dir_child returned %08lx\n", Status);
        free_fileref(fr);
        return Status;
    }

    fr->parent = fileref;

    fr->dc = dc;
    dc->fileref = fr;

    ExAcquireResourceExclusiveLite(&fileref->fcb->nonpaged->dir_children_lock, true);
    InsertTailList(&fileref->children, &fr->list_entry);
    ExReleaseResourceLite(&fileref->fcb->nonpaged->dir_children_lock);

    increase_fileref_refcount(fileref);

    fr->created = true;
    mark_fileref_dirty(fr);

    if (fr->fcb->type == BTRFS_FT_DIR)
        fr->fcb->fileref = fr;

    fr->fcb->subvol->parent = fileref->fcb->subvol->id;

    free_fileref(fr);

    // change fcb's INODE_ITEM

    fcb->inode_item.transid = Vcb->superblock.generation;
    fcb->inode_item.sequence++;
    fcb->inode_item.size += utf8->Length * 2;

    if (!ccb->user_set_change_time)
        fcb->inode_item.ctime = now;

    if (!ccb->user_set_write_time)
        fcb->inode_item.mtime = now;

    fcb->inode_item_changed = true;
    mark_fcb_dirty(fcb);

    fcb->subvol->root_item.ctime = now;
    fcb->subvol->root_item.ctransid = Vcb->superblock.generation;

    send_notification_fileref(fr, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_ACTION_ADDED, NULL);
    send_notification_fileref(fr->parent, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_ACTION_MODIFIED, NULL);

    le = subvol->fcbs.Flink;
    while (le != &subvol->fcbs) {
        struct _fcb* fcb2 = CONTAINING_RECORD(le, struct _fcb, list_entry);
        LIST_ENTRY* le2 = fcb2->extents.Flink;

        while (le2 != &fcb2->extents) {
            extent* ext = CONTAINING_RECORD(le2, extent, list_entry);

            if (!ext->ignore)
                ext->unique = false;

            le2 = le2->Flink;
        }

        le = le->Flink;
    }

    Status = do_write(Vcb, Irp);

    free_trees(Vcb);

    if (!NT_SUCCESS(Status))
        ERR("do_write returned %08lx\n", Status);

    return Status;
}

// Adds subvol to the folder dirid of parent, under a name that is still free there.
static NTSTATUS name_subvol(device_extension* Vcb, root* parent, uint64_t dirid, root* subvol, char* name, PIRP Irp) {
    NTSTATUS Status;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    struct btrfs_dir_item* di[2];
    struct btrfs_root_ref* rr;
    struct btrfs_inode_item* ii;
    uint64_t index;
    uint16_t len, disize;
    size_t base = strlen(name);

    // "name", then "name (2)" and so on
    for (unsigned int n = 2;; n++) {
        len = (uint16_t)strlen(name);

        searchkey.objectid = dirid;
        searchkey.type = BTRFS_DIR_ITEM_KEY;
        searchkey.offset = calc_crc32c(0xfffffffe, (uint8_t*)name, len);

        Status = find_item(Vcb, parent, &tp, &searchkey, false, Irp);
        if (!NT_SUCCESS(Status))
            return Status;

        if (keycmp(tp.item->key, searchkey))
            break;

        if (n == 100)
            return STATUS_OBJECT_NAME_COLLISION;

        sprintf(&name[base], " (%u)", n);
    }

    searchkey.type = BTRFS_DIR_INDEX_KEY;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(Vcb, parent, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    index = tp.item->key.objectid == dirid && tp.item->key.type == BTRFS_DIR_INDEX_KEY ? tp.item->key.offset + 1 : 2;

    disize = (uint16_t)sizeof(struct btrfs_dir_item) + len;

    for (unsigned int i = 0; i < 2; i++) {
        di[i] = ExAllocatePoolWithTag(PagedPool, disize, ALLOC_TAG);
        if (!di[i])
            return STATUS_INSUFFICIENT_RESOURCES;

        di[i]->location.objectid = subvol->id;
        di[i]->location.type = BTRFS_ROOT_ITEM_KEY;
        di[i]->location.offset = 0xffffffffffffffff;
        di[i]->transid = Vcb->superblock.generation;
        di[i]->data_len = 0;
        di[i]->name_len = len;
        di[i]->type = BTRFS_FT_DIR;
        RtlCopyMemory(&di[i][1], name, len);

        Status = insert_tree_item(Vcb, parent, dirid, i == 0 ? BTRFS_DIR_ITEM_KEY : BTRFS_DIR_INDEX_KEY,
                                  i == 0 ? calc_crc32c(0xfffffffe, (uint8_t*)name, len) : index, di[i], disize, NULL, Irp);
        if (!NT_SUCCESS(Status))
            return Status;
    }

    rr = ExAllocatePoolWithTag(PagedPool, sizeof(struct btrfs_root_ref) + len, ALLOC_TAG);
    if (!rr)
        return STATUS_INSUFFICIENT_RESOURCES;

    rr->dirid = dirid;
    rr->sequence = index;
    rr->name_len = len;
    RtlCopyMemory(&rr[1], name, len);

    Status = add_root_ref(Vcb, subvol->id, parent->id, rr, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = update_root_backref(Vcb, subvol->id, parent->id, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    subvol->parent = parent->id;

    // a folder's size counts each name twice

    searchkey.type = BTRFS_INODE_ITEM_KEY;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(Vcb, parent, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    if (tp.item->key.objectid != dirid || tp.item->key.type != BTRFS_INODE_ITEM_KEY || tp.item->size < sizeof(struct btrfs_inode_item))
        return STATUS_INTERNAL_ERROR;

    searchkey.offset = tp.item->key.offset;

    ii = ExAllocatePoolWithTag(PagedPool, sizeof(struct btrfs_inode_item), ALLOC_TAG);
    if (!ii)
        return STATUS_INSUFFICIENT_RESOURCES;

    RtlCopyMemory(ii, tp.item->data, sizeof(struct btrfs_inode_item));
    ii->size += len * 2;
    ii->transid = Vcb->superblock.generation;
    ii->sequence++;

    Status = delete_tree_item(Vcb, &tp);
    if (!NT_SUCCESS(Status))
        return Status;

    return insert_tree_item(Vcb, parent, dirid, BTRFS_INODE_ITEM_KEY, searchkey.offset, ii, sizeof(struct btrfs_inode_item), NULL, Irp);
}

/* Windows can't run from a read-only snapshot, and running from a writable one would change it. So this makes
 * a writable copy beside it, named "2026-12-27 14.05 Copy of ...". Nothing is on the disk until the caller saves
 * the volume. */
NTSTATUS copy_boot_snapshot(device_extension* Vcb, root* snapshot, root** copy, PIRP Irp) {
    NTSTATUS Status;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    struct btrfs_root_ref* rr;
    root* parent = NULL;
    LARGE_INTEGER time, local;
    TIME_FIELDS tf;
    uint64_t dirid;
    char name[256];
    size_t start, len;

    searchkey.objectid = snapshot->id;
    searchkey.type = BTRFS_ROOT_BACKREF_KEY;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(Vcb, Vcb->root_root, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    if (tp.item->key.objectid != snapshot->id || tp.item->key.type != BTRFS_ROOT_BACKREF_KEY || tp.item->size < sizeof(struct btrfs_root_ref))
        return STATUS_INTERNAL_ERROR;

    rr = (struct btrfs_root_ref*)tp.item->data;

    if (tp.item->size < sizeof(struct btrfs_root_ref) + rr->name_len)
        return STATUS_INTERNAL_ERROR;

    for (LIST_ENTRY* le = Vcb->roots.Flink; le != &Vcb->roots; le = le->Flink) {
        root* r = CONTAINING_RECORD(le, root, list_entry);

        if (r->id == tp.item->key.offset)
            parent = r;
    }

    if (!parent)
        return STATUS_INTERNAL_ERROR;

    if (parent->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY)
        return STATUS_ACCESS_DENIED;

    KeQuerySystemTime(&time);
    ExSystemTimeToLocalTime(&time, &local);
    RtlTimeToTimeFields(&local, &tf);
    sprintf(name, "%04i-%02i-%02i %02i.%02i Copy of ", tf.Year, tf.Month, tf.Day, tf.Hour, tf.Minute);

    // keep room for a number at the end, and don't cut a character in two
    start = strlen(name);
    len = min(rr->name_len, sizeof(name) - start - sizeof(" (99)"));

    while (len < rr->name_len && len > 0 && (((uint8_t*)&rr[1])[len] & 0xc0) == 0x80) {
        len--;
    }

    RtlCopyMemory(&name[start], &rr[1], len);
    name[start + len] = 0;
    dirid = rr->dirid;

    Status = copy_subvol(Vcb, snapshot, false, copy, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    return name_subvol(Vcb, parent, dirid, *copy, name, Irp);
}

// Makes the Windows that is running now the one that starts by default.
static NTSTATUS set_default_subvol(device_extension* Vcb, KPROCESSOR_MODE processor_mode, PIRP Irp) {
    static const char name[] = "default";
    NTSTATUS Status;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    struct btrfs_dir_item* di;
    root* subvol;
    uint16_t disize = sizeof(struct btrfs_dir_item) + sizeof(name) - 1;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), processor_mode))
        return STATUS_PRIVILEGE_NOT_HELD;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    di = ExAllocatePoolWithTag(PagedPool, disize, ALLOC_TAG);
    if (!di)
        return STATUS_INSUFFICIENT_RESOURCES;

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    subvol = Vcb->root_fileref->fcb->subvol;

    di->location.objectid = subvol->id;
    di->location.type = BTRFS_ROOT_ITEM_KEY;
    di->location.offset = 0xffffffffffffffff;
    di->transid = Vcb->superblock.generation;
    di->data_len = 0;
    di->name_len = sizeof(name) - 1;
    di->type = BTRFS_FT_DIR;
    RtlCopyMemory(&di[1], name, sizeof(name) - 1);

    searchkey.objectid = Vcb->superblock.root_dir_objectid;
    searchkey.type = BTRFS_DIR_ITEM_KEY;
    searchkey.offset = calc_crc32c(0xfffffffe, (uint8_t*)name, sizeof(name) - 1);

    Status = find_item(Vcb, Vcb->root_root, &tp, &searchkey, false, Irp);

    if (NT_SUCCESS(Status) && !keycmp(tp.item->key, searchkey))
        Status = delete_tree_item(Vcb, &tp);

    if (NT_SUCCESS(Status))
        Status = insert_tree_item(Vcb, Vcb->root_root, searchkey.objectid, searchkey.type, searchkey.offset, di, disize, NULL, Irp);

    if (NT_SUCCESS(Status)) {
        Vcb->superblock.incompat_flags |= BTRFS_FEATURE_INCOMPAT_DEFAULT_SUBVOL;
        Vcb->need_write = true;
        Status = do_flush(Vcb);
    } else {
        ERR("could not change the default subvolume: %08lx\n", Status);
        ExFreePool(di);
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS create_snapshot(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG length, PIRP Irp) {
    PFILE_OBJECT subvol_obj;
    NTSTATUS Status;
    btrfs_create_snapshot* bcs = data;
    fcb* subvol_fcb;
    HANDLE subvolh;
    bool readonly, posix, owner, changed = false;
    ANSI_STRING utf8;
    UNICODE_STRING nameus;
    ULONG len;
    fcb* fcb;
    ccb* ccb;
    file_ref *fileref, *fr2;

#if defined(_WIN64)
    if (IoIs32bitProcess(Irp)) {
        btrfs_create_snapshot32* bcs32 = data;

        if (length < offsetof(btrfs_create_snapshot32, name))
            return STATUS_INVALID_PARAMETER;

        if (length < offsetof(btrfs_create_snapshot32, name) + bcs32->namelen)
            return STATUS_INVALID_PARAMETER;

        subvolh = Handle32ToHandle(bcs32->subvol);

        nameus.Buffer = bcs32->name;
        nameus.Length = nameus.MaximumLength = bcs32->namelen;

        readonly = bcs32->readonly;
        posix = bcs32->posix;
    } else {
#endif
        if (length < offsetof(btrfs_create_snapshot, name))
            return STATUS_INVALID_PARAMETER;

        if (length < offsetof(btrfs_create_snapshot, name) + bcs->namelen)
            return STATUS_INVALID_PARAMETER;

        subvolh = bcs->subvol;

        nameus.Buffer = bcs->name;
        nameus.Length = nameus.MaximumLength = bcs->namelen;

        readonly = bcs->readonly;
        posix = bcs->posix;
#if defined(_WIN64)
    }
#endif

    if (!subvolh)
        return STATUS_INVALID_PARAMETER;

    if (!FileObject || !FileObject->FsContext)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (!fcb || !ccb || fcb->type != BTRFS_FT_DIR)
        return STATUS_INVALID_PARAMETER;

    fileref = ccb->fileref;

    if (!fileref) {
        ERR("fileref was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (!(ccb->access & FILE_ADD_SUBDIRECTORY)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    if (is_subvol_readonly(fcb->subvol, Irp))
        return STATUS_ACCESS_DENIED;

    Status = check_file_name_valid(&nameus, posix, false);
    if (!NT_SUCCESS(Status))
        return Status;

    if (txf_reserved(fileref, &nameus))
        return STATUS_ACCESS_DENIED;

    utf8.Buffer = NULL;

    Status = utf16_to_utf8(NULL, 0, &len, nameus.Buffer, nameus.Length);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 failed with error %08lx\n", Status);
        return Status;
    }

    if (len == 0) {
        ERR("utf16_to_utf8 returned a length of 0\n");
        return STATUS_INTERNAL_ERROR;
    }

    if (len > 0xffff) {
        ERR("len was too long\n");
        return STATUS_INVALID_PARAMETER;
    }

    utf8.MaximumLength = utf8.Length = (USHORT)len;
    utf8.Buffer = ExAllocatePoolWithTag(PagedPool, utf8.Length, ALLOC_TAG);

    if (!utf8.Buffer) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    Status = utf16_to_utf8(utf8.Buffer, len, &len, nameus.Buffer, nameus.Length);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 failed with error %08lx\n", Status);
        goto end2;
    }

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    // no need for fcb_lock as we have tree_lock exclusively
    Status = open_fileref(fcb->Vcb, &fr2, &nameus, fileref, false, NULL, NULL, PagedPool, ccb->case_sensitive || posix, Irp);

    if (NT_SUCCESS(Status)) {
        if (!fr2->deleted) {
            WARN("file already exists\n");
            free_fileref(fr2);
            Status = STATUS_OBJECT_NAME_COLLISION;
            goto end3;
        } else
            free_fileref(fr2);
    } else if (!NT_SUCCESS(Status) && Status != STATUS_OBJECT_NAME_NOT_FOUND) {
        ERR("open_fileref returned %08lx\n", Status);
        goto end3;
    }

    if (!name_fits(fcb, &utf8, NULL, NULL)) {
        Status = STATUS_FILE_SYSTEM_LIMITATION;
        goto end3;
    }

    Status = ObReferenceObjectByHandle(subvolh, 0, *IoFileObjectType, Irp->RequestorMode, (void**)&subvol_obj, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("ObReferenceObjectByHandle returned %08lx\n", Status);
        goto end3;
    }

    if (subvol_obj->DeviceObject != FileObject->DeviceObject) {
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    subvol_fcb = subvol_obj->FsContext;
    if (!subvol_fcb || subvol_fcb == Vcb->volume_fcb) {
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (subvol_fcb->inode != subvol_fcb->subvol->root_item.root_dirid) {
        WARN("handle inode was %I64x, expected %I64x\n", subvol_fcb->inode, subvol_fcb->subvol->root_item.root_dirid);
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    ccb = subvol_obj->FsContext2;

    if (!ccb) {
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (!(ccb->access & FILE_TRAVERSE)) {
        WARN("insufficient privileges\n");
        Status = STATUS_ACCESS_DENIED;
        goto end;
    }

    if (fcb == Vcb->dummy_fcb) {
        Status = STATUS_ACCESS_DENIED;
        goto end;
    }

    // As in Linux: a snapshot copies files that only their owner may give away, such as the rights on them.
    ExAcquireResourceSharedLite(subvol_fcb->Header.Resource, true);
    owner = linux_owner(subvol_fcb, Irp->RequestorMode);
    ExReleaseResourceLite(subvol_fcb->Header.Resource);

    if (!owner) {
        Status = STATUS_ACCESS_DENIED;
        goto end;
    }

    // clear unique flag on extents of open files in subvol
    if (!IsListEmpty(&subvol_fcb->subvol->fcbs)) {
        LIST_ENTRY* le = subvol_fcb->subvol->fcbs.Flink;

        while (le != &subvol_fcb->subvol->fcbs) {
            struct _fcb* openfcb = CONTAINING_RECORD(le, struct _fcb, list_entry);
            LIST_ENTRY* le2;

            le2 = openfcb->extents.Flink;

            while (le2 != &openfcb->extents) {
                extent* ext = CONTAINING_RECORD(le2, extent, list_entry);

                ext->unique = false;

                le2 = le2->Flink;
            }

            le = le->Flink;
        }
    }

    Status = do_create_snapshot(Vcb, FileObject, subvol_fcb, &utf8, &nameus, readonly, &changed, Irp);

    if (NT_SUCCESS(Status)) {
        file_ref* fr;

        Status = open_fileref(Vcb, &fr, &nameus, fileref, false, NULL, NULL, PagedPool, false, Irp);

        if (!NT_SUCCESS(Status)) {
            ERR("open_fileref returned %08lx\n", Status);
            Status = STATUS_SUCCESS;
        } else {
            send_notification_fileref(fr, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_ACTION_ADDED, NULL);
            free_fileref(fr);
        }
    } else if (changed) {
        ERR("do_create_snapshot returned %08lx\n", Status);
        write_failed(Vcb, Status);
    }

end:
    ObDereferenceObject(subvol_obj);

end3:
    ExReleaseResourceLite(&Vcb->tree_lock);

end2:
    ExFreePool(utf8.Buffer);

    return Status;
}

static NTSTATUS create_subvol(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, PIRP Irp) {
    btrfs_create_subvol* bcs;
    fcb *fcb, *rootfcb = NULL;
    ccb* ccb;
    file_ref* fileref;
    NTSTATUS Status;
    uint64_t id;
    root* r = NULL;
    LARGE_INTEGER time;
    struct btrfs_timespec now;
    ULONG len;
    uint16_t irsize;
    UNICODE_STRING nameus;
    ANSI_STRING utf8;
    struct btrfs_inode_ref* ir;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    SECURITY_SUBJECT_CONTEXT subjcont;
    PSID owner;
    BOOLEAN defaulted;
    uint64_t* root_num;
    file_ref *fr = NULL, *fr2;
    dir_child* dc = NULL;
    bool captured = false;
    SECURITY_DESCRIPTOR* newsd = NULL;

    fcb = FileObject->FsContext;
    if (!fcb) {
        ERR("error - fcb was NULL\n");
        return STATUS_INTERNAL_ERROR;
    }

    ccb = FileObject->FsContext2;
    if (!ccb) {
        ERR("error - ccb was NULL\n");
        return STATUS_INTERNAL_ERROR;
    }

    fileref = ccb->fileref;

    if (fcb->type != BTRFS_FT_DIR) {
        ERR("parent FCB was not a directory\n");
        return STATUS_NOT_A_DIRECTORY;
    }

    if (!fileref) {
        ERR("fileref was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (fileref->deleted || fcb->deleted) {
        ERR("parent has been deleted\n");
        return STATUS_FILE_DELETED;
    }

    if (!(ccb->access & FILE_ADD_SUBDIRECTORY)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    if (is_subvol_readonly(fcb->subvol, Irp))
        return STATUS_ACCESS_DENIED;

    if (fcb == Vcb->dummy_fcb)
        return STATUS_ACCESS_DENIED;

    if (!data || datalen < sizeof(btrfs_create_subvol))
        return STATUS_INVALID_PARAMETER;

    bcs = (btrfs_create_subvol*)data;

    if (offsetof(btrfs_create_subvol, name[0]) + bcs->namelen > datalen)
        return STATUS_INVALID_PARAMETER;

    nameus.Length = nameus.MaximumLength = bcs->namelen;
    nameus.Buffer = bcs->name;

    Status = check_file_name_valid(&nameus, bcs->posix, false);
    if (!NT_SUCCESS(Status))
        return Status;

    if (txf_reserved(fileref, &nameus))
        return STATUS_ACCESS_DENIED;

    utf8.Buffer = NULL;

    Status = utf16_to_utf8(NULL, 0, &len, nameus.Buffer, nameus.Length);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 failed with error %08lx\n", Status);
        return Status;
    }

    if (len == 0) {
        ERR("utf16_to_utf8 returned a length of 0\n");
        return STATUS_INTERNAL_ERROR;
    }

    if (len > 0xffff) {
        ERR("len was too long\n");
        return STATUS_INVALID_PARAMETER;
    }

    utf8.MaximumLength = utf8.Length = (USHORT)len;
    utf8.Buffer = ExAllocatePoolWithTag(PagedPool, utf8.Length, ALLOC_TAG);

    if (!utf8.Buffer) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    Status = utf16_to_utf8(utf8.Buffer, len, &len, nameus.Buffer, nameus.Length);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 failed with error %08lx\n", Status);
        goto end2;
    }

    // A failure further down sets C: read-only, so the token is captured once, before any change.
    Status = capture_caller(&subjcont);
    if (!NT_SUCCESS(Status))
        goto end2;

    captured = true;

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    // no need for fcb_lock as we have tree_lock exclusively
    Status = open_fileref(fcb->Vcb, &fr2, &nameus, fileref, false, NULL, NULL, PagedPool, ccb->case_sensitive || bcs->posix, Irp);

    if (NT_SUCCESS(Status)) {
        if (!fr2->deleted) {
            WARN("file already exists\n");
            free_fileref(fr2);
            Status = STATUS_OBJECT_NAME_COLLISION;
            ExReleaseResourceLite(&Vcb->tree_lock);
            goto end2;
        } else
            free_fileref(fr2);
    } else if (!NT_SUCCESS(Status) && Status != STATUS_OBJECT_NAME_NOT_FOUND) {
        ERR("open_fileref returned %08lx\n", Status);
        ExReleaseResourceLite(&Vcb->tree_lock);
        goto end2;
    }

    if (!name_fits(fcb, &utf8, NULL, NULL)) {
        ExReleaseResourceLite(&Vcb->tree_lock);
        Status = STATUS_FILE_SYSTEM_LIMITATION;
        goto end2;
    }

    // The rules too, as a failure from here on sets C: read-only.
    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    Status = SeAssignSecurity(fcb->sd, NULL, (void**)&newsd, true, &subjcont, IoGetFileObjectGenericMapping(), PagedPool);

    ExReleaseResourceLite(fcb->Header.Resource);

    if (NT_SUCCESS(Status) && (!newsd || !sd_fits(Vcb, newsd)))
        Status = STATUS_INVALID_SECURITY_DESCR;

    if (!NT_SUCCESS(Status)) {
        ERR("SeAssignSecurity returned %08lx\n", Status);
        ExReleaseResourceLite(&Vcb->tree_lock);
        goto end2;
    }

    id = InterlockedIncrement64(&Vcb->root_root->lastinode);
    Status = create_root(Vcb, id, &r, false, 0, Irp);

    if (!NT_SUCCESS(Status)) {
        ERR("create_root returned %08lx\n", Status);
        goto end;
    }

    TRACE("created root %I64x\n", id);

    if (!Vcb->uuid_root) {
        root* uuid_root;

        TRACE("uuid root doesn't exist, creating it\n");

        Status = create_root(Vcb, BTRFS_UUID_TREE_OBJECTID, &uuid_root, false, 0, Irp);

        if (!NT_SUCCESS(Status)) {
            ERR("create_root returned %08lx\n", Status);
            goto end;
        }

        Vcb->uuid_root = uuid_root;
    }

    root_num = ExAllocatePoolWithTag(PagedPool, sizeof(uint64_t), ALLOC_TAG);
    if (!root_num) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    tp.tree = NULL;

    do {
        get_uuid(r->root_item.uuid);

        RtlCopyMemory(&searchkey.objectid, &r->root_item.uuid[0], sizeof(uint64_t));
        searchkey.type = BTRFS_UUID_KEY_SUBVOL;
        RtlCopyMemory(&searchkey.offset, &r->root_item.uuid[sizeof(uint64_t)],
                      sizeof(uint64_t));

        Status = find_item(Vcb, Vcb->uuid_root, &tp, &searchkey, false, Irp);
    } while (NT_SUCCESS(Status) && !keycmp(searchkey, tp.item->key));

    *root_num = r->id;

    Status = insert_tree_item(Vcb, Vcb->uuid_root, searchkey.objectid, searchkey.type, searchkey.offset, root_num, sizeof(uint64_t), NULL, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("insert_tree_item returned %08lx\n", Status);
        ExFreePool(root_num);
        goto end;
    }

    r->root_item.inode.generation = 1;
    r->root_item.inode.size = 3;
    r->root_item.inode.nbytes = Vcb->superblock.nodesize;
    r->root_item.inode.nlink = 1;
    r->root_item.inode.mode = __S_IFDIR | S_IRUSR | S_IWUSR | S_IXUSR | S_IRGRP | S_IXGRP | S_IROTH | S_IXOTH; // 40755
    r->root_item.inode.flags = BTRFS_INODE_ROOT_ITEM_INIT;

    if (bcs->readonly)
        r->root_item.flags |= BTRFS_ROOT_SUBVOL_RDONLY;

    r->root_item.root_dirid = BTRFS_FIRST_FREE_OBJECTID;
    r->root_item.bytes_used = Vcb->superblock.nodesize;
    r->root_item.ctransid = Vcb->superblock.generation;
    r->root_item.otransid = Vcb->superblock.generation;
    r->root_item.ctime = now;
    r->root_item.otime = now;

    // add .. inode to new subvol

    rootfcb = create_fcb(Vcb, PagedPool);
    if (!rootfcb) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    rootfcb->Vcb = Vcb;

    rootfcb->subvol = r;
    rootfcb->type = BTRFS_FT_DIR;
    rootfcb->inode = BTRFS_FIRST_FREE_OBJECTID;
    rootfcb->hash = calc_crc32c(0xffffffff, (uint8_t*)&rootfcb->inode, sizeof(uint64_t)); // FIXME - we can hardcode this

    rootfcb->inode_item.generation = Vcb->superblock.generation;
    rootfcb->inode_item.transid = Vcb->superblock.generation;
    rootfcb->inode_item.nlink = 1;
    rootfcb->inode_item.mode = __S_IFDIR | inherit_mode(fileref->fcb, true);
    rootfcb->inode_item.atime = rootfcb->inode_item.ctime = rootfcb->inode_item.mtime = rootfcb->inode_item.otime = now;
    rootfcb->inode_item.gid = GID_NOBODY;

    rootfcb->atts = get_file_attributes(Vcb, rootfcb->subvol, rootfcb->inode, rootfcb->type, false, true, Irp);

    if (r->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY)
        rootfcb->atts |= FILE_ATTRIBUTE_READONLY;

    rootfcb->sd = newsd;
    newsd = NULL;

    Status = RtlGetOwnerSecurityDescriptor(rootfcb->sd, &owner, &defaulted);
    if (!NT_SUCCESS(Status)) {
        ERR("RtlGetOwnerSecurityDescriptor returned %08lx\n", Status);
        rootfcb->inode_item.uid = UID_NOBODY;
        rootfcb->sd_dirty = true;
    } else {
        rootfcb->inode_item.uid = sid_to_uid(owner);
        rootfcb->sd_dirty = rootfcb->inode_item.uid == UID_NOBODY;
    }

    find_gid(rootfcb, fileref->fcb, &subjcont);

    rootfcb->inode_item_changed = true;

    acquire_fcb_lock_exclusive(Vcb);
    add_fcb_to_subvol(rootfcb);
    InsertTailList(&Vcb->all_fcbs, &rootfcb->list_entry_all);
    r->fcbs_version++;
    release_fcb_lock(Vcb);

    rootfcb->Header.IsFastIoPossible = fast_io_possible(rootfcb);
    rootfcb->Header.AllocationSize.QuadPart = 0;
    rootfcb->Header.FileSize.QuadPart = 0;
    rootfcb->Header.ValidDataLength.QuadPart = 0;

    rootfcb->created = true;

    if (fileref->fcb->inode_item.flags & BTRFS_INODE_COMPRESS)
        rootfcb->inode_item.flags |= BTRFS_INODE_COMPRESS;

    rootfcb->prop_compression = fileref->fcb->prop_compression;
    rootfcb->prop_compression_changed = rootfcb->prop_compression != PropCompression_None;

    r->lastinode = rootfcb->inode;
    r->first_new_inode = r->lastinode + 1;

    // add INODE_REF

    irsize = (uint16_t)(sizeof(struct btrfs_inode_ref) + sizeof(DOTDOT) - 1);
    ir = ExAllocatePoolWithTag(PagedPool, irsize, ALLOC_TAG);
    if (!ir) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    ir->index = 0;
    ir->name_len = sizeof(DOTDOT) - 1;
    RtlCopyMemory(&ir[1], DOTDOT, ir->name_len);

    Status = insert_tree_item(Vcb, r, r->root_item.root_dirid, BTRFS_INODE_REF_KEY, r->root_item.root_dirid, ir, irsize, NULL, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("insert_tree_item returned %08lx\n", Status);
        ExFreePool(ir);
        goto end;
    }

    // create fileref for entry in other subvolume

    fr = create_fileref(Vcb);
    if (!fr) {
        ERR("out of memory\n");

        reap_fcb(rootfcb);

        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    fr->fcb = rootfcb;

    mark_fcb_dirty(rootfcb);

    Status = add_dir_child(fileref->fcb, r->id, true, &utf8, &nameus, BTRFS_FT_DIR,
                           &dc, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("add_dir_child returned %08lx\n", Status);
        free_fileref(fr);
        fr = NULL;
        goto end;
    }

    fr->parent = fileref;

    fr->dc = dc;
    dc->fileref = fr;

    fr->fcb->hash_ptrs = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 512, ALLOC_TAG);
    if (!fr->fcb->hash_ptrs) {
        ERR("out of memory\n");
        free_fileref(fr);
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(fr->fcb->hash_ptrs, sizeof(LIST_ENTRY*) * 512);

    fr->fcb->hash_ptrs_uc = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 256, ALLOC_TAG);
    if (!fr->fcb->hash_ptrs_uc) {
        ERR("out of memory\n");
        free_fileref(fr);
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(fr->fcb->hash_ptrs_uc, sizeof(LIST_ENTRY*) * 256);

    ExAcquireResourceExclusiveLite(&fileref->fcb->nonpaged->dir_children_lock, true);
    InsertTailList(&fileref->children, &fr->list_entry);
    ExReleaseResourceLite(&fileref->fcb->nonpaged->dir_children_lock);

    increase_fileref_refcount(fileref);

    if (fr->fcb->type == BTRFS_FT_DIR)
        fr->fcb->fileref = fr;

    fr->created = true;
    mark_fileref_dirty(fr);

    // change fcb->subvol's ROOT_ITEM

    fcb->subvol->root_item.ctransid = Vcb->superblock.generation;
    fcb->subvol->root_item.ctime = now;

    // change fcb's INODE_ITEM

    fcb->inode_item.transid = Vcb->superblock.generation;
    fcb->inode_item.size += utf8.Length * 2;
    fcb->inode_item.sequence++;

    if (!ccb->user_set_change_time)
        fcb->inode_item.ctime = now;

    if (!ccb->user_set_write_time)
        fcb->inode_item.mtime = now;

    fcb->inode_item_changed = true;
    mark_fcb_dirty(fcb);

    fr->fcb->subvol->parent = fcb->subvol->id;

    Status = STATUS_SUCCESS;

end:
    if (!NT_SUCCESS(Status)) {
        ERR("create_subvol returned %08lx\n", Status);
        write_failed(Vcb, Status);
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    if (NT_SUCCESS(Status)) {
        send_notification_fileref(fr, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_ACTION_ADDED, NULL);
        send_notification_fileref(fr->parent, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_ACTION_MODIFIED, NULL);
    }

end2:
    if (newsd)
        ExFreePool(newsd);

    if (captured)
        SeReleaseSubjectContext(&subjcont);

    if (fr)
        free_fileref(fr);

    return Status;
}

static NTSTATUS get_inode_info(PFILE_OBJECT FileObject, void* data, ULONG length) {
    btrfs_inode_info* bii = data;
    fcb* fcb;
    ccb* ccb;
    bool old_style;

    if (length < offsetof(btrfs_inode_info, disk_size_zstd))
        return STATUS_BUFFER_OVERFLOW;

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb)
        return STATUS_INVALID_PARAMETER;

    ccb = FileObject->FsContext2;

    if (!ccb)
        return STATUS_INVALID_PARAMETER;

    if (!(ccb->access & FILE_READ_ATTRIBUTES)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (fcb->ads)
        fcb = ccb->fileref->parent->fcb;

    old_style = length < offsetof(btrfs_inode_info, sparse_size) + sizeof(((btrfs_inode_info*)NULL)->sparse_size);

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    bii->subvol = fcb->subvol->id;
    bii->inode = fcb->inode;
    bii->top = fcb->Vcb->root_fileref->fcb == fcb ? true : false;
    bii->type = fcb->type;
    bii->uid = fcb->inode_item.uid;
    bii->gid = fcb->inode_item.gid;
    bii->mode = fcb->inode_item.mode;

    if (fcb->inode_item.rdev == 0)
        bii->rdev = 0;
    else
        bii->rdev = makedev((fcb->inode_item.rdev & 0xFFFFFFFFFFF) >> 20, fcb->inode_item.rdev & 0xFFFFF);

    bii->flags = fcb->inode_item.flags;

    bii->inline_length = 0;
    bii->disk_size_uncompressed = 0;
    bii->disk_size_zlib = 0;
    bii->disk_size_lzo = 0;

    if (!old_style) {
        bii->disk_size_zstd = 0;
        bii->sparse_size = 0;
    }

    if (fcb->type != BTRFS_FT_DIR) {
        uint64_t last_end = 0;
        LIST_ENTRY* le;
        bool extents_inline = false;

        le = fcb->extents.Flink;
        while (le != &fcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (!ext->ignore) {
                if (!old_style && ext->offset > last_end)
                    bii->sparse_size += ext->offset - last_end;

                if (ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
                    bii->inline_length += ext->datalen - (uint16_t)offsetof(struct btrfs_file_extent_item, disk_bytenr);
                    last_end = ext->offset + ext->extent_data.ram_bytes;
                    extents_inline = true;
                } else {
                    // FIXME - compressed extents with a hole in them are counted more than once
                    if (ext->extent_data.disk_num_bytes != 0) {
                        switch (ext->extent_data.compression) {
                            case BTRFS_COMPRESS_NONE:
                                bii->disk_size_uncompressed += ext->extent_data.num_bytes;
                                break;

                            case BTRFS_COMPRESS_ZLIB:
                                bii->disk_size_zlib += ext->extent_data.disk_num_bytes;
                                break;

                            case BTRFS_COMPRESS_LZO:
                                bii->disk_size_lzo += ext->extent_data.disk_num_bytes;
                                break;

                            case BTRFS_COMPRESS_ZSTD:
                                if (!old_style)
                                    bii->disk_size_zstd += ext->extent_data.disk_num_bytes;
                                break;
                        }
                    }

                    last_end = ext->offset + ext->extent_data.num_bytes;
                }
            }

            le = le->Flink;
        }

        if (!extents_inline && !old_style && sector_align(fcb->inode_item.size, fcb->Vcb->superblock.sectorsize) > last_end)
            bii->sparse_size += sector_align(fcb->inode_item.size, fcb->Vcb->superblock.sectorsize) - last_end;

        if (length >= offsetof(btrfs_inode_info, num_extents) + sizeof(((btrfs_inode_info*)NULL)->num_extents)) {
            struct btrfs_file_extent_item* last_ed2 = NULL;

            le = fcb->extents.Flink;

            bii->num_extents = 0;

            while (le != &fcb->extents) {
                extent* ext = CONTAINING_RECORD(le, extent, list_entry);

                if (!ext->ignore && ext->extent_data.type != BTRFS_FILE_EXTENT_INLINE) {
                    if (ext->extent_data.disk_num_bytes != 0) {
                        if (!last_ed2 || ext->extent_data.offset != last_ed2->offset + last_ed2->num_bytes)
                            bii->num_extents++;

                        last_ed2 = &ext->extent_data;
                    } else
                        last_ed2 = NULL;
                }

                le = le->Flink;
            }
        }
    }

    switch (fcb->prop_compression) {
        case PropCompression_Zlib:
            bii->compression_type = BTRFS_COMPRESS_ZLIB;
            break;

        case PropCompression_LZO:
            bii->compression_type = BTRFS_COMPRESS_LZO;
            break;

        case PropCompression_ZSTD:
            bii->compression_type = BTRFS_COMPRESS_ZSTD;
            break;

        default:
            bii->compression_type = BTRFS_COMPRESS_ANY;
            break;
    }

    ExReleaseResourceLite(fcb->Header.Resource);

    return STATUS_SUCCESS;
}

static NTSTATUS set_inode_info(PFILE_OBJECT FileObject, void* data, ULONG length, PIRP Irp) {
    btrfs_set_inode_info* bsii = data;
    NTSTATUS Status;
    fcb* fcb;
    ccb* ccb;

    if (length < sizeof(btrfs_set_inode_info))
        return STATUS_INVALID_PARAMETER;

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb)
        return STATUS_INVALID_PARAMETER;

    ccb = FileObject->FsContext2;

    if (!ccb)
        return STATUS_INVALID_PARAMETER;

    // The owner, group and mode also follow linux_change_allowed below, as chmod and chown do. The shell extension
    // opens a file with WRITE_DAC to change them.
    if (Irp->RequestorMode == UserMode &&
        (((bsii->flags_changed || bsii->compression_type_changed) && !(ccb->access & FILE_WRITE_ATTRIBUTES)) ||
         ((bsii->mode_changed || bsii->uid_changed || bsii->gid_changed) && !(ccb->access & (FILE_WRITE_ATTRIBUTES | WRITE_DAC))))) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (bsii->flags_changed && bsii->flags & ~BTRFS_INODE_KNOWN)
        return STATUS_INVALID_PARAMETER;

    if (bsii->compression_type_changed && bsii->compression_type > BTRFS_COMPRESS_ZSTD)
        return STATUS_INVALID_PARAMETER;

    if (fcb->ads)
        fcb = ccb->fileref->parent->fcb;

    if (is_subvol_readonly(fcb->subvol, Irp)) {
        WARN("trying to change inode on readonly subvolume\n");
        return STATUS_ACCESS_DENIED;
    }

    // nocow and compression are mutually exclusive
    if (bsii->flags_changed && bsii->flags & BTRFS_INODE_NODATACOW && bsii->flags & BTRFS_INODE_COMPRESS)
        return STATUS_INVALID_PARAMETER;

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (bsii->mode_changed || bsii->uid_changed || bsii->gid_changed) {
        Status = linux_change_allowed(fcb, ccb->access, Irp->RequestorMode, bsii->uid_changed ? bsii->uid : fcb->inode_item.uid,
                                      bsii->gid_changed ? bsii->gid : fcb->inode_item.gid,
                                      bsii->mode_changed ? (fcb->inode_item.mode & ~07777) | (bsii->mode & 07777) : fcb->inode_item.mode);
        if (!NT_SUCCESS(Status))
            goto end;
    }

    // As chattr in Linux: only root makes a file immutable or append-only, or takes it back.
    if (bsii->flags_changed && (bsii->flags ^ fcb->inode_item.flags) & (BTRFS_INODE_IMMUTABLE | BTRFS_INODE_APPEND) &&
        !linux_root(Irp->RequestorMode)) {
        Status = STATUS_ACCESS_DENIED;
        goto end;
    }

    if (bsii->flags_changed) {
        if (fcb->type != BTRFS_FT_DIR && fcb->inode_item.size > 0 &&
            (bsii->flags & BTRFS_INODE_NODATACOW) != (fcb->inode_item.flags & BTRFS_INODE_NODATACOW)) {
            WARN("trying to change nocow flag on non-empty file\n");
            Status = STATUS_INVALID_PARAMETER;
            goto end;
        }

        // The others are the driver's own, such as the one for space that a file reserved.
        fcb->inode_item.flags = (fcb->inode_item.flags & ~BTRFS_INODE_SETTABLE) | (bsii->flags & BTRFS_INODE_SETTABLE);

        if (fcb->inode_item.flags & BTRFS_INODE_NODATACOW)
            fcb->inode_item.flags |= BTRFS_INODE_NODATASUM;
        else
            fcb->inode_item.flags &= ~(uint64_t)BTRFS_INODE_NODATASUM;
    }

    if (bsii->mode_changed) {
        fcb->inode_item.mode &= ~07777;
        fcb->inode_item.mode |= bsii->mode & 07777;
    }

    if (bsii->uid_changed && fcb->inode_item.uid != bsii->uid) {
        fcb->inode_item.uid = bsii->uid;

        if (!fcb->sd_linux) {
            fcb->sd_dirty = true;
            fcb->sd_deleted = false;
        }
    }

    if (bsii->gid_changed)
        fcb->inode_item.gid = bsii->gid;

    if (fcb->sd_linux && (bsii->mode_changed || bsii->uid_changed || bsii->gid_changed))
        linux_rules_changed(fcb);

    if (bsii->compression_type_changed) {
        switch (bsii->compression_type) {
            case BTRFS_COMPRESS_ANY:
                fcb->prop_compression = PropCompression_None;
            break;

            case BTRFS_COMPRESS_ZLIB:
                fcb->prop_compression = PropCompression_Zlib;
            break;

            case BTRFS_COMPRESS_LZO:
                fcb->prop_compression = PropCompression_LZO;
            break;

            case BTRFS_COMPRESS_ZSTD:
                fcb->prop_compression = PropCompression_ZSTD;
            break;
        }

        fcb->prop_compression_changed = true;
    }

    if (bsii->flags_changed || bsii->mode_changed || bsii->uid_changed || bsii->gid_changed || bsii->compression_type_changed) {
        fcb->inode_item_changed = true;
        mark_fcb_dirty(fcb);
    }

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(fcb->Header.Resource);

    return Status;
}

static NTSTATUS get_devices(device_extension* Vcb, void* data, ULONG length) {
    btrfs_device* dev = NULL;
    NTSTATUS Status = STATUS_SUCCESS;
    LIST_ENTRY* le;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    le = Vcb->devices.Flink;
    while (le != &Vcb->devices) {
        device* dev2 = CONTAINING_RECORD(le, device, list_entry);
        ULONG structlen;

        if (length < sizeof(btrfs_device) - sizeof(WCHAR)) {
            Status = STATUS_BUFFER_OVERFLOW;
            goto end;
        }

        if (!dev)
            dev = data;
        else {
            dev->next_entry = sizeof(btrfs_device) - sizeof(WCHAR) + dev->namelen;
            dev = (btrfs_device*)((uint8_t*)dev + dev->next_entry);
        }

        structlen = length - offsetof(btrfs_device, namelen);

        if (dev2->devobj) {
            Status = dev_ioctl(dev2->devobj, IOCTL_MOUNTDEV_QUERY_DEVICE_NAME, NULL, 0, &dev->namelen, structlen, true, NULL);
            if (!NT_SUCCESS(Status))
                goto end;

            dev->missing = false;
        } else {
            dev->namelen = 0;
            dev->missing = true;
        }

        dev->next_entry = 0;
        dev->dev_id = dev2->devitem.devid;
        dev->readonly = (Vcb->readonly || dev2->readonly) ? true : false;
        dev->device_number = dev2->disk_num;
        dev->partition_number = dev2->part_num;
        dev->size = dev2->devitem.total_bytes;

        if (dev2->devobj) {
            GET_LENGTH_INFORMATION gli;

            Status = dev_ioctl(dev2->devobj, IOCTL_DISK_GET_LENGTH_INFO, NULL, 0, &gli, sizeof(gli), true, NULL);
            if (!NT_SUCCESS(Status))
                goto end;

            dev->max_size = gli.Length.QuadPart;
        } else
            dev->max_size = dev->size;

        RtlCopyMemory(dev->stats, dev2->stats, sizeof(uint64_t) * 5);

        length -= sizeof(btrfs_device) - sizeof(WCHAR) + dev->namelen;

        le = le->Flink;
    }

end:
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS get_usage(device_extension* Vcb, void* data, ULONG length, PIRP Irp) {
    btrfs_usage* usage = (btrfs_usage*)data;
    btrfs_usage* lastbue = NULL;
    NTSTATUS Status;
    LIST_ENTRY* le;

    if (length < sizeof(btrfs_usage))
        return STATUS_BUFFER_OVERFLOW;

    if (!Vcb->chunk_usage_found) {
        ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

        if (!Vcb->chunk_usage_found)
            Status = find_chunk_usage(Vcb, Irp);
        else
            Status = STATUS_SUCCESS;

        ExReleaseResourceLite(&Vcb->tree_lock);

        if (!NT_SUCCESS(Status)) {
            ERR("find_chunk_usage returned %08lx\n", Status);
            return Status;
        }
    }

    length -= offsetof(btrfs_usage, devices);

    ExAcquireResourceSharedLite(&Vcb->chunk_lock, true);

    le = Vcb->chunks.Flink;
    while (le != &Vcb->chunks) {
        bool addnew = false;

        chunk* c = CONTAINING_RECORD(le, chunk, list_entry);

        if (!lastbue) // first entry
            addnew = true;
        else {
            btrfs_usage* bue = usage;

            addnew = true;

            while (true) {
                if (bue->type == c->chunk_item->type) {
                    addnew = false;
                    break;
                }

                if (bue->next_entry == 0)
                    break;
                else
                    bue = (btrfs_usage*)((uint8_t*)bue + bue->next_entry);
            }
        }

        if (addnew) {
            btrfs_usage* bue;
            LIST_ENTRY* le2;
            uint64_t factor;

            if (!lastbue) {
                bue = usage;
            } else {
                if (length < offsetof(btrfs_usage, devices)) {
                    Status = STATUS_BUFFER_OVERFLOW;
                    goto end;
                }

                length -= offsetof(btrfs_usage, devices);

                lastbue->next_entry = offsetof(btrfs_usage, devices) + (ULONG)(lastbue->num_devices * sizeof(btrfs_usage_device));

                bue = (btrfs_usage*)((uint8_t*)lastbue + lastbue->next_entry);
            }

            bue->next_entry = 0;
            bue->type = c->chunk_item->type;
            bue->size = 0;
            bue->used = 0;
            bue->num_devices = 0;

            if (c->chunk_item->type & BTRFS_BLOCK_GROUP_RAID0)
                factor = c->chunk_item->num_stripes;
            else if (c->chunk_item->type & BTRFS_BLOCK_GROUP_RAID10)
                factor = c->chunk_item->num_stripes / c->chunk_item->sub_stripes;
            else if (c->chunk_item->type & BTRFS_BLOCK_GROUP_RAID5)
                factor = c->chunk_item->num_stripes - 1;
            else if (c->chunk_item->type & BTRFS_BLOCK_GROUP_RAID6)
                factor = c->chunk_item->num_stripes - 2;
            else
                factor = 1;

            le2 = le;
            while (le2 != &Vcb->chunks) {
                chunk* c2 = CONTAINING_RECORD(le2, chunk, list_entry);

                if (c2->chunk_item->type == c->chunk_item->type) {
                    uint16_t i;
                    uint64_t stripesize;

                    bue->size += c2->chunk_item->length;
                    bue->used += c2->used;

                    stripesize = c2->chunk_item->length / factor;

                    for (i = 0; i < c2->chunk_item->num_stripes; i++) {
                        uint64_t j;
                        bool found = false;

                        for (j = 0; j < bue->num_devices; j++) {
                            if (bue->devices[j].dev_id == c2->chunk_item->stripe[i].devid) {
                                bue->devices[j].alloc += stripesize;
                                found = true;
                                break;
                            }
                        }

                        if (!found) {
                            if (length < sizeof(btrfs_usage_device)) {
                                Status = STATUS_BUFFER_OVERFLOW;
                                goto end;
                            }

                            length -= sizeof(btrfs_usage_device);

                            bue->devices[bue->num_devices].dev_id = c2->chunk_item->stripe[i].devid;
                            bue->devices[bue->num_devices].alloc = stripesize;
                            bue->num_devices++;
                        }
                    }
                }

                le2 = le2->Flink;
            }

            lastbue = bue;
        }

        le = le->Flink;
    }

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(&Vcb->chunk_lock);

    return Status;
}

static NTSTATUS is_volume_mounted(device_extension* Vcb, PIRP Irp) {
    NTSTATUS Status;
    ULONG cc;
    IO_STATUS_BLOCK iosb;
    bool verify = false;
    LIST_ENTRY* le;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    le = Vcb->devices.Flink;
    while (le != &Vcb->devices) {
        device* dev = CONTAINING_RECORD(le, device, list_entry);

        if (dev->devobj && dev->removable) {
            Status = dev_ioctl(dev->devobj, IOCTL_STORAGE_CHECK_VERIFY, NULL, 0, &cc, sizeof(ULONG), false, &iosb);

            if (iosb.Information != sizeof(ULONG))
                cc = 0;

            if (Status == STATUS_VERIFY_REQUIRED || (NT_SUCCESS(Status) && cc != dev->change_count)) {
                dev->devobj->Flags |= DO_VERIFY_VOLUME;
                verify = true;
            }

            if (NT_SUCCESS(Status) && iosb.Information == sizeof(ULONG))
                dev->change_count = cc;

            if (!NT_SUCCESS(Status) || verify) {
                IoSetHardErrorOrVerifyDevice(Irp, dev->devobj);
                ExReleaseResourceLite(&Vcb->tree_lock);

                return verify ? STATUS_VERIFY_REQUIRED : Status;
            }
        }

        le = le->Flink;
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    return STATUS_SUCCESS;
}

static NTSTATUS fs_get_statistics(void* buffer, DWORD buflen, ULONG_PTR* retlen) {
    FILESYSTEM_STATISTICS* fss;

    WARN("STUB: FSCTL_FILESYSTEM_GET_STATISTICS\n");

    // This is hideously wrong, but at least it stops SMB from breaking

    if (buflen < sizeof(FILESYSTEM_STATISTICS))
        return STATUS_BUFFER_TOO_SMALL;

    fss = buffer;
    RtlZeroMemory(fss, sizeof(FILESYSTEM_STATISTICS));

    fss->Version = 1;
    fss->FileSystemType = FILESYSTEM_STATISTICS_TYPE_NTFS;
    fss->SizeOfCompleteStructure = sizeof(FILESYSTEM_STATISTICS);

    *retlen = sizeof(FILESYSTEM_STATISTICS);

    return STATUS_SUCCESS;
}

static NTSTATUS set_sparse(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG length, PIRP Irp) {
    FILE_SET_SPARSE_BUFFER* fssb = data;
    NTSTATUS Status;
    bool set;
    fcb* fcb;
    ccb* ccb = FileObject->FsContext2;
    file_ref* fileref = ccb ? ccb->fileref : NULL;

    if (data && length < sizeof(FILE_SET_SPARSE_BUFFER))
        return STATUS_INVALID_PARAMETER;

    if (!FileObject) {
        ERR("FileObject was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    fcb = FileObject->FsContext;

    if (!fcb) {
        ERR("FCB was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (!ccb) {
        ERR("CCB was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (Irp->RequestorMode == UserMode && !(ccb->access & FILE_WRITE_ATTRIBUTES)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (!fileref) {
        ERR("no fileref\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (fcb->ads) {
        fileref = fileref->parent;
        fcb = fileref->fcb;
    }

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb->type != BTRFS_FT_REG_FILE) {
        WARN("FileObject did not point to a file\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (fssb)
        set = fssb->SetSparse;
    else
        set = true;

    if (set) {
        fcb->atts |= FILE_ATTRIBUTE_SPARSE_FILE;
        fcb->atts_changed = true;
    } else {
        ULONG defda;

        fcb->atts &= ~FILE_ATTRIBUTE_SPARSE_FILE;
        fcb->atts_changed = true;

        defda = get_file_attributes(Vcb, fcb->subvol, fcb->inode, fcb->type,
                                    fileref && fileref->dc && fileref->dc->name.Length >= sizeof(WCHAR) && fileref->dc->name.Buffer[0] == '.', true, Irp);

        fcb->atts_deleted = defda == fcb->atts;
    }

    mark_fcb_dirty(fcb);
    queue_notification_fcb(fileref, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_ACTION_MODIFIED, NULL);

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(fcb->Header.Resource);
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS zero_data(device_extension* Vcb, fcb* fcb, uint64_t start, uint64_t length, PIRP Irp, LIST_ENTRY* rollback) {
    NTSTATUS Status;
    bool make_inline, compress;
    uint64_t start_data, end_data;
    ULONG buf_head;
    uint8_t* data;

    make_inline = fcb->inode_item.size <= Vcb->options.max_inline || fcb_is_inline(fcb);

    if (!make_inline)
        compress = write_fcb_compressed(fcb);

    if (make_inline) {
        start_data = 0;
        end_data = fcb->inode_item.size;
        buf_head = (ULONG)offsetof(struct btrfs_file_extent_item, disk_bytenr);
    } else if (compress) {
        start_data = start & ~(uint64_t)(COMPRESSED_EXTENT_SIZE - 1);
        end_data = min(sector_align(start + length, COMPRESSED_EXTENT_SIZE),
                       sector_align(fcb->inode_item.size, Vcb->superblock.sectorsize));
        buf_head = 0;
    } else {
        start_data = start & ~(uint64_t)(Vcb->superblock.sectorsize - 1);
        end_data = sector_align(start + length, Vcb->superblock.sectorsize);
        buf_head = 0;
    }

    data = ExAllocatePoolWithTag(PagedPool, (ULONG)(buf_head + end_data - start_data), ALLOC_TAG);
    if (!data) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    RtlZeroMemory(data + buf_head, (ULONG)(end_data - start_data));

    if (start > start_data || start + length < end_data) {
        Status = read_file(fcb, data + buf_head, start_data, end_data - start_data, NULL, Irp);

        if (!NT_SUCCESS(Status)) {
            ERR("read_file returned %08lx\n", Status);
            ExFreePool(data);
            return Status;
        }
    }

    RtlZeroMemory(data + buf_head + start - start_data, (ULONG)length);

    if (make_inline) {
        uint8_t compress_type;
        unsigned int inline_len;
        struct btrfs_file_extent_item* ed = (struct btrfs_file_extent_item*)data;

        Status = excise_extents(Vcb, fcb, 0, sector_align(end_data, Vcb->superblock.sectorsize), Irp, rollback);
        if (!NT_SUCCESS(Status)) {
            ERR("excise_extents returned %08lx\n", Status);
            ExFreePool(data);
            return Status;
        }

        if (write_fcb_compressed(fcb)) {
            Status = compress_inline(fcb, data + offsetof(struct btrfs_file_extent_item, disk_bytenr),
                                     end_data, &compress_type, &inline_len);
            if (!NT_SUCCESS(Status)) {
                ERR("compress_inline returned %08lx\n", Status);
                ExFreePool(data);
                return Status;
            }
        } else {
            compress_type = BTRFS_COMPRESS_NONE;
            inline_len = end_data;
        }

        ed->generation = Vcb->superblock.generation;
        ed->ram_bytes = end_data;
        ed->compression = compress_type;
        ed->encryption = 0;
        ed->other_encoding = 0;
        ed->type = BTRFS_FILE_EXTENT_INLINE;

        Status = add_extent_to_fcb(fcb, 0, ed,
                                   offsetof(struct btrfs_file_extent_item, disk_bytenr) + inline_len,
                                   false, NULL, rollback);
        if (!NT_SUCCESS(Status)) {
            ERR("add_extent_to_fcb returned %08lx\n", Status);
            ExFreePool(data);
            return Status;
        }

        ExFreePool(data);

        fcb->inode_item.nbytes += end_data;
    } else if (compress) {
        Status = write_compressed(fcb, start_data, end_data, data, Irp, rollback);

        ExFreePool(data);

        if (!NT_SUCCESS(Status)) {
            ERR("write_compressed returned %08lx\n", Status);
            return Status;
        }
    } else {
        Status = do_write_file(fcb, start_data, end_data, data, Irp, false, 0, rollback);

        ExFreePool(data);

        if (!NT_SUCCESS(Status)) {
            ERR("do_write_file returned %08lx\n", Status);
            return Status;
        }
    }

    return STATUS_SUCCESS;
}

// Drops a part of the file from the cache, also what was not written yet. False if someone still has it mapped.
// The caller holds the file's lock.
bool purge_pages(fcb* fcb, uint64_t start, uint64_t length) {
    bool all = true;
    LARGE_INTEGER offset;

    // In parts, because the size is a ULONG here. 0 means the whole file, but waits for ever if it is still mapped.
    for (uint64_t done = 0; done < length; done += 0x40000000) {
        offset.QuadPart = start + done;

        if (!CcPurgeCacheSection(&fcb->nonpaged->segment_object, &offset, (ULONG)min(length - done, 0x40000000), false))
            all = false;
    }

    return all;
}

// Writes a part of the file out of the cache, and drops it there. STATUS_PURGE_FAILED if someone still has it mapped.
// The caller holds tree_lock and the file's lock.
static NTSTATUS drop_pages(fcb* fcb, uint64_t start, uint64_t length) {
    IO_STATUS_BLOCK iosb = { .Status = STATUS_SUCCESS };
    LARGE_INTEGER offset;

    for (uint64_t done = 0; done < length; done += 0x40000000) {
        offset.QuadPart = start + done;
        CcFlushCache(&fcb->nonpaged->segment_object, &offset, (ULONG)min(length - done, 0x40000000), &iosb);

        if (!NT_SUCCESS(iosb.Status))
            break;
    }

    // What a volume can't write before it goes is lost. Its file would stay open, and keep the volume too.
    if (!NT_SUCCESS(iosb.Status) && !fcb->Vcb->removing)
        return iosb.Status;

    return purge_pages(fcb, start, length) ? iosb.Status : STATUS_PURGE_FAILED;
}

// Windows Defender maps a file to scan it, after this request. While it does, a change that the mapped pages would not
// show must fail with STATUS_PURGE_FAILED. The filter manager then ends the scan and tries the change again.
static NTSTATUS set_purge_failure_mode(PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    fcb* fcb = IrpSp->FileObject->FsContext;
    NTSTATUS Status = STATUS_SUCCESS;
    ULONG flags;
    bool late_purge;

    if (Irp->RequestorMode != KernelMode)
        return STATUS_INVALID_PARAMETER;

    if (fcb->type == BTRFS_FT_DIR && !fcb->ads)
        return STATUS_FILE_IS_A_DIRECTORY;

    if (IrpSp->Parameters.FileSystemControl.InputBufferLength < sizeof(ULONG) || !Irp->AssociatedIrp.SystemBuffer)
        return STATUS_BUFFER_TOO_SMALL;

    flags = *(ULONG*)Irp->AssociatedIrp.SystemBuffer;

    // A shrink keeps size_lock until the cache has dropped the old pages. No scan may map them before.
    ExAcquireResourceExclusiveLite(&fcb->nonpaged->size_lock, true);
    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (flags == SET_PURGE_FAILURE_MODE_ENABLED)
        fcb->scans++;
    else if (flags == SET_PURGE_FAILURE_MODE_DISABLED && fcb->scans)
        fcb->scans--;
    else
        Status = STATUS_INVALID_PARAMETER;

    late_purge = fcb->purge_to && !fcb->scans;

    ExReleaseResourceLite(fcb->Header.Resource);
    ExReleaseResourceLite(&fcb->nonpaged->size_lock);

    if (late_purge) {
        // Again, because writing the cache needs tree_lock, which comes first.
        ExAcquireResourceSharedLite(&fcb->Vcb->tree_lock, true);
        ExAcquireResourceExclusiveLite(&fcb->nonpaged->size_lock, true);
        ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

        // If another program has it mapped, the next scan tries again.
        if (!fcb->scans && NT_SUCCESS(drop_pages(fcb, 0, fcb->purge_to)))
            fcb->purge_to = 0;

        ExReleaseResourceLite(fcb->Header.Resource);
        ExReleaseResourceLite(&fcb->nonpaged->size_lock);
        ExReleaseResourceLite(&fcb->Vcb->tree_lock);
    }

    return Status;
}

// Whether this part of the file can change now: no scan has it, or its pages could be dropped first.
bool scan_lets_go(fcb* fcb, uint64_t start, uint64_t length) {
    return !fcb->scans || NT_SUCCESS(drop_pages(fcb, start, length));
}

static NTSTATUS set_zero_data(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG length, PIRP Irp) {
    FILE_ZERO_DATA_INFORMATION* fzdi = data;
    NTSTATUS Status;
    fcb* fcb;
    ccb* ccb;
    file_ref* fileref;
    LIST_ENTRY rollback, *le;
    LARGE_INTEGER time;
    struct btrfs_timespec now;
    uint64_t start, end, offset, beyond;
    extent* ext;
    IO_STATUS_BLOCK iosb;

    if (!data || length < sizeof(FILE_ZERO_DATA_INFORMATION))
        return STATUS_INVALID_PARAMETER;

    if (!FileObject) {
        ERR("FileObject was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (fzdi->BeyondFinalZero.QuadPart == fzdi->FileOffset.QuadPart)
        return STATUS_SUCCESS;

    if (fzdi->FileOffset.QuadPart < 0 || fzdi->BeyondFinalZero.QuadPart < fzdi->FileOffset.QuadPart) {
        WARN("BeyondFinalZero was less than FileOffset (%I64x < %I64x)\n", fzdi->BeyondFinalZero.QuadPart, fzdi->FileOffset.QuadPart);
        return STATUS_INVALID_PARAMETER;
    }

    fcb = FileObject->FsContext;

    if (!fcb) {
        ERR("FCB was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    ccb = FileObject->FsContext2;

    if (!ccb) {
        ERR("ccb was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (Irp->RequestorMode == UserMode && !(ccb->access & FILE_WRITE_DATA)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    fileref = ccb->fileref;

    if (!fileref) {
        ERR("fileref was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    InitializeListHead(&rollback);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    CcFlushCache(FileObject->SectionObjectPointer, NULL, 0, &iosb);

    if (fcb->type != BTRFS_FT_REG_FILE) {
        WARN("FileObject did not point to a file\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (fcb->ads) {
        ERR("FileObject is stream\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if ((uint64_t)fzdi->FileOffset.QuadPart >= fcb->inode_item.size) {
        Status = STATUS_SUCCESS;
        goto end;
    }

    // As NTFS: nothing past the end of the file. zero_data would write there, past its buffer.
    offset = fzdi->FileOffset.QuadPart;
    beyond = min((uint64_t)fzdi->BeyondFinalZero.QuadPart, fcb->inode_item.size);

    if (!scan_lets_go(fcb, offset, beyond - offset)) {
        Status = STATUS_PURGE_FAILED;
        goto end;
    }

    ext = NULL;
    le = fcb->extents.Flink;
    while (le != &fcb->extents) {
        extent* ext2 = CONTAINING_RECORD(le, extent, list_entry);

        if (!ext2->ignore) {
            ext = ext2;
            break;
        }

        le = le->Flink;
    }

    if (!ext) {
        Status = STATUS_SUCCESS;
        goto end;
    }

    if (ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
        Status = zero_data(Vcb, fcb, offset, beyond - offset, Irp, &rollback);
        if (!NT_SUCCESS(Status)) {
            ERR("zero_data returned %08lx\n", Status);
            goto end;
        }
    } else {
        start = sector_align(offset, Vcb->superblock.sectorsize);

        if (beyond == fcb->inode_item.size)
            end = sector_align(fcb->inode_item.size, Vcb->superblock.sectorsize);
        else
            end = (beyond >> Vcb->sector_shift) << Vcb->sector_shift;

        if (end <= start) {
            Status = zero_data(Vcb, fcb, offset, beyond - offset, Irp, &rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("zero_data returned %08lx\n", Status);
                goto end;
            }
        } else {
            if (start > offset) {
                Status = zero_data(Vcb, fcb, offset, start - offset, Irp, &rollback);
                if (!NT_SUCCESS(Status)) {
                    ERR("zero_data returned %08lx\n", Status);
                    goto end;
                }
            }

            if (end < beyond) {
                Status = zero_data(Vcb, fcb, end, beyond - end, Irp, &rollback);
                if (!NT_SUCCESS(Status)) {
                    ERR("zero_data returned %08lx\n", Status);
                    goto end;
                }
            }

            if (end > start) {
                Status = excise_extents(Vcb, fcb, start, end, Irp, &rollback);
                if (!NT_SUCCESS(Status)) {
                    ERR("excise_extents returned %08lx\n", Status);
                    goto end;
                }
            }
        }
    }

    CcPurgeCacheSection(FileObject->SectionObjectPointer, &fzdi->FileOffset, (ULONG)(beyond - offset), false);

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    purge_kernel_eas(fcb);
    fcb->inode_item.transid = Vcb->superblock.generation;
    fcb->inode_item.sequence++;

    if (!ccb->user_set_change_time)
        fcb->inode_item.ctime = now;

    if (!ccb->user_set_write_time)
        fcb->inode_item.mtime = now;

    fcb->extents_changed = true;
    fcb->rewrite_extents = true;
    fcb->inode_item_changed = true;
    mark_fcb_dirty(fcb);

    queue_notification_fcb(fileref, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_ACTION_MODIFIED, NULL);

    fcb->subvol->root_item.ctransid = Vcb->superblock.generation;
    fcb->subvol->root_item.ctime = now;

    Status = STATUS_SUCCESS;

end:
    if (!NT_SUCCESS(Status))
        do_rollback(Vcb, &rollback);
    else
        clear_rollback(&rollback);

    ExReleaseResourceLite(fcb->Header.Resource);
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

#ifndef FSCTL_QUERY_FILE_REGIONS
#define FSCTL_QUERY_FILE_REGIONS CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 161, METHOD_BUFFERED, FILE_ANY_ACCESS)
#define FILE_REGION_USAGE_VALID_CACHED_DATA 1
typedef struct { LONGLONG FileOffset; LONGLONG Length; ULONG DesiredUsage; } FILE_REGION_INPUT;
typedef struct { LONGLONG FileOffset; LONGLONG Length; ULONG Usage; ULONG Reserved; } FILE_REGION_INFO;
typedef struct { ULONG Flags; ULONG TotalRegionEntryCount; ULONG RegionEntryCount; ULONG Reserved; FILE_REGION_INFO Region[1]; } FILE_REGION_OUTPUT;
#endif

// Says which parts of a file hold valid data. Here it is always the whole file: holes read as zeros.
// Windows can't register its own Store packages without an answer.
static NTSTATUS query_file_regions(PFILE_OBJECT FileObject, void* buffer, ULONG inlen, ULONG outlen, ULONG_PTR* retlen) {
    FILE_REGION_OUTPUT* out = buffer;
    uint64_t start = 0, length = INT64_MAX, size;
    fcb* fcb;

    if (!FileObject || !FileObject->FsContext || !FileObject->FsContext2)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (fcb == fcb->Vcb->volume_fcb || (!fcb->ads && fcb->type != BTRFS_FT_REG_FILE))
        return STATUS_INVALID_PARAMETER;

    if (inlen > 0) {
        FILE_REGION_INPUT* in = buffer;

        if (inlen < sizeof(FILE_REGION_INPUT) || in->FileOffset < 0 || in->Length <= 0 ||
            !(in->DesiredUsage & FILE_REGION_USAGE_VALID_CACHED_DATA))
            return STATUS_INVALID_PARAMETER;

        start = in->FileOffset;
        length = in->Length;
    }

    if (outlen < sizeof(FILE_REGION_OUTPUT))
        return STATUS_BUFFER_TOO_SMALL;

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);
    size = fcb->ads ? fcb->adsdata.Length : fcb->inode_item.size;
    ExReleaseResourceLite(fcb->Header.Resource);

    RtlZeroMemory(out, sizeof(FILE_REGION_OUTPUT));

    if (start > size || (start == size && size > 0)) {
        *retlen = offsetof(FILE_REGION_OUTPUT, Region);
        return STATUS_SUCCESS;
    }

    out->TotalRegionEntryCount = out->RegionEntryCount = 1;
    out->Region[0].FileOffset = start;
    out->Region[0].Length = min(length, size - start);
    out->Region[0].Usage = size > 0 ? FILE_REGION_USAGE_VALID_CACHED_DATA : 0;
    *retlen = sizeof(FILE_REGION_OUTPUT);

    return STATUS_SUCCESS;
}

// METHOD_NEITHER: inbuf and outbuf are the caller's own pointers.
static NTSTATUS query_ranges(PFILE_OBJECT FileObject, PIRP Irp, void* inbuf, ULONG inbuflen, void* outbuf, ULONG outbuflen, ULONG_PTR* retlen) {
    NTSTATUS Status;
    fcb* fcb;
    LIST_ENTRY* le;
    FILE_ALLOCATED_RANGE_BUFFER in, *ranges;
    ULONG i = 0, max = 1;
    uint64_t last_start, last_end;

    TRACE("FSCTL_QUERY_ALLOCATED_RANGES\n");

    if (!FileObject) {
        ERR("FileObject was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (!inbuf || inbuflen < sizeof(FILE_ALLOCATED_RANGE_BUFFER) || !outbuf)
        return STATUS_INVALID_PARAMETER;

    try {
        if (Irp->RequestorMode != KernelMode)
            ProbeForRead(inbuf, sizeof(in), 1);

        copy_guarded(&in, inbuf, sizeof(in));
    } except (EXCEPTION_EXECUTE_HANDLER) {
        return GetExceptionCode();
    }

    if (in.FileOffset.QuadPart < 0 || in.Length.QuadPart < 0)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb) {
        ERR("FCB was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    for (le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        max++;
    }

    max = min(max, outbuflen / sizeof(FILE_ALLOCATED_RANGE_BUFFER));

    ranges = max > 0 ? ExAllocatePoolWithTag(PagedPool, max * sizeof(FILE_ALLOCATED_RANGE_BUFFER), ALLOC_TAG) : NULL;
    if (max > 0 && !ranges) {
        ExReleaseResourceLite(fcb->Header.Resource);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    // If file is not marked as sparse, claim the whole thing as an allocated range

    if (!(fcb->atts & FILE_ATTRIBUTE_SPARSE_FILE)) {
        if (fcb->inode_item.size == 0)
            Status = STATUS_SUCCESS;
        else if (max < 1)
            Status = STATUS_BUFFER_TOO_SMALL;
        else {
            ranges[i].FileOffset.QuadPart = 0;
            ranges[i].Length.QuadPart = fcb->inode_item.size;
            i++;
            Status = STATUS_SUCCESS;
        }

        goto end;

    }

    le = fcb->extents.Flink;

    last_start = 0;
    last_end = 0;

    while (le != &fcb->extents) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);

        if (!ext->ignore) {
            uint64_t len = ext->extent_data.type == BTRFS_FILE_EXTENT_REG || ext->extent_data.type == BTRFS_FILE_EXTENT_PREALLOC ? ext->extent_data.num_bytes : ext->extent_data.ram_bytes;

            if (ext->offset > last_end) { // first extent after a hole
                if (last_end > last_start) {
                    if (i < max) {
                        ranges[i].FileOffset.QuadPart = last_start;
                        ranges[i].Length.QuadPart = min(fcb->inode_item.size, last_end) - last_start;
                        i++;
                    } else {
                        Status = STATUS_BUFFER_TOO_SMALL;
                        goto end;
                    }
                }

                last_start = ext->offset;
            }

            last_end = ext->offset + len;
        }

        le = le->Flink;
    }

    if (last_end > last_start) {
        if (i < max) {
            ranges[i].FileOffset.QuadPart = last_start;
            ranges[i].Length.QuadPart = min(fcb->inode_item.size, last_end) - last_start;
            i++;
        } else {
            Status = STATUS_BUFFER_TOO_SMALL;
            goto end;
        }
    }

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(fcb->Header.Resource);

    if (i > 0) {
        NTSTATUS Status2 = return_buffer(Irp, outbuf, ranges, i * sizeof(FILE_ALLOCATED_RANGE_BUFFER), true);

        if (!NT_SUCCESS(Status2)) {
            Status = Status2;
            i = 0;
        }
    }

    if (ranges)
        ExFreePool(ranges);

    *retlen = i * sizeof(FILE_ALLOCATED_RANGE_BUFFER);

    return Status;
}

static NTSTATUS get_object_id(PFILE_OBJECT FileObject, FILE_OBJECTID_BUFFER* buf, ULONG buflen, ULONG_PTR* retlen) {
    fcb* fcb;

    TRACE("(%p, %p, %lx, %p)\n", FileObject, buf, buflen, retlen);

    if (!FileObject) {
        ERR("FileObject was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (!buf || buflen < sizeof(FILE_OBJECTID_BUFFER))
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb) {
        ERR("FCB was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    RtlCopyMemory(&buf->ObjectId[0], &fcb->inode, sizeof(uint64_t));
    RtlCopyMemory(&buf->ObjectId[sizeof(uint64_t)], &fcb->subvol->id, sizeof(uint64_t));

    ExReleaseResourceLite(fcb->Header.Resource);

    RtlZeroMemory(&buf->ExtendedInfo, sizeof(buf->ExtendedInfo));

    *retlen = sizeof(FILE_OBJECTID_BUFFER);

    return STATUS_SUCCESS;
}

// Writes what the cache holds of all files. A file that fails doesn't stop the others, and the first error comes back.
// The caller holds tree_lock for itself.
static NTSTATUS flush_fcb_caches(device_extension* Vcb) {
    NTSTATUS Status = STATUS_SUCCESS;

    for (LIST_ENTRY* le = Vcb->all_fcbs.Flink; le != &Vcb->all_fcbs; le = le->Flink) {
        struct _fcb* fcb = CONTAINING_RECORD(le, struct _fcb, list_entry_all);
        IO_STATUS_BLOCK iosb;

        if (fcb->type == BTRFS_FT_DIR || fcb->deleted || !fcb->nonpaged->segment_object.DataSectionObject)
            continue;

        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

        if (!NT_SUCCESS(iosb.Status)) {
            ERR("CcFlushCache returned %08lx\n", iosb.Status);

            if (NT_SUCCESS(Status))
                Status = iosb.Status;
        }
    }

    return Status;
}

// Saves the whole volume, with what the cache holds of all files.
NTSTATUS flush_volume(device_extension* Vcb) {
    NTSTATUS Status, Status2;

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    Status = flush_fcb_caches(Vcb);
    Status2 = do_flush(Vcb);

    ExReleaseResourceLite(&Vcb->tree_lock);

    return NT_SUCCESS(Status) ? Status2 : Status;
}

// Whoever locks or lets go of a volume may change the disk past us, so the cache keeps nothing of it. This can close
// the last file, which tears down a volume that is going: the caller holds one of open_files until it is done.
// Returns the first error of a write.
NTSTATUS drop_fcb_caches(device_extension* Vcb) {
    NTSTATUS Status = STATUS_SUCCESS, Status2;

    for (LIST_ENTRY* le = Vcb->all_fcbs.Flink; le != &Vcb->all_fcbs; le = le->Flink) {
        struct _fcb* fcb = CONTAINING_RECORD(le, struct _fcb, list_entry_all);

        if (fcb->type == BTRFS_FT_DIR || fcb->deleted || !fcb->nonpaged->segment_object.DataSectionObject)
            continue;

        ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);
        Status2 = drop_pages(fcb, 0, fcb->Header.FileSize.QuadPart);
        ExReleaseResourceLite(fcb->Header.Resource);

        if (!NT_SUCCESS(Status2) && Status2 != STATUS_PURGE_FAILED && NT_SUCCESS(Status))
            Status = Status2;
    }

    return Status;
}

// Whether a program runs from the volume or has a file mapped. Both use the file without an open handle, and keep the
// volume. The caller holds tree_lock for itself.
static bool has_mapped_files(device_extension* Vcb) {
    for (LIST_ENTRY* le = Vcb->all_fcbs.Flink; le != &Vcb->all_fcbs; le = le->Flink) {
        struct _fcb* fcb = CONTAINING_RECORD(le, struct _fcb, list_entry_all);
        bool mapped;

        if (fcb->type == BTRFS_FT_DIR)
            continue;

        ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);
        mapped = !MmFlushImageSection(&fcb->nonpaged->segment_object, MmFlushForDelete);
        ExReleaseResourceLite(fcb->Header.Resource);

        if (mapped)
            return true;
    }

    return false;
}

static NTSTATUS lock_volume(device_extension* Vcb, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    NTSTATUS Status, Status2;
    KIRQL irql;
    bool lock_paused_balance = false;

    TRACE("FSCTL_LOCK_VOLUME\n");

    if (Vcb->scrub.thread) {
        WARN("cannot lock while scrub running\n");
        return STATUS_DEVICE_NOT_READY;
    }

    if (Vcb->balance.thread) {
        WARN("cannot lock while balance running\n");
        return STATUS_DEVICE_NOT_READY;
    }

    TRACE("locking volume\n");

    FsRtlNotifyVolumeEvent(IrpSp->FileObject, FSRTL_VOLUME_LOCK);

    if (Vcb->locked)
        return STATUS_SUCCESS;

    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    if (Vcb->root_fileref && Vcb->root_fileref->fcb && (Vcb->root_fileref->open_count > 0 || has_open_children(Vcb->root_fileref) ||
        txf_busy(Vcb))) {
        Status = STATUS_ACCESS_DENIED;
        ExReleaseResourceLite(&Vcb->fileref_lock);
        goto end;
    }

    ExReleaseResourceLite(&Vcb->fileref_lock);

    if (Vcb->balance.thread && KeReadStateEvent(&Vcb->balance.event)) {
        ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);
        KeClearEvent(&Vcb->balance.event);
        ExReleaseResourceLite(&Vcb->tree_lock);

        lock_paused_balance = true;
    }

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    if (has_mapped_files(Vcb)) {
        ExReleaseResourceLite(&Vcb->tree_lock);
        Status = STATUS_ACCESS_DENIED;
        goto end;
    }

    Status = drop_fcb_caches(Vcb);

    if (Vcb->need_write && !Vcb->readonly) {
        Status2 = do_write(Vcb, Irp);

        if (!NT_SUCCESS(Status2))
            Status = Status2;
    }

    // This save or an earlier one failed, so the disk misses changes.
    if (Vcb->failed)
        Status = STATUS_MEDIA_WRITE_PROTECTED;

    free_trees(Vcb);

    ExReleaseResourceLite(&Vcb->tree_lock);

    if (!NT_SUCCESS(Status)) {
        ERR("could not save the volume before locking it: %08lx\n", Status);
        goto end;
    }

    IoAcquireVpbSpinLock(&irql);

    if (!(Vcb->Vpb->Flags & VPB_LOCKED)) {
        Vcb->Vpb->Flags |= VPB_LOCKED;
        Vcb->locked = true;
        Vcb->locked_fileobj = IrpSp->FileObject;
        Vcb->lock_paused_balance = lock_paused_balance;
    } else {
        Status = STATUS_ACCESS_DENIED;
        IoReleaseVpbSpinLock(irql);

        if (lock_paused_balance)
            KeSetEvent(&Vcb->balance.event, 0, false);

        goto end;
    }

    IoReleaseVpbSpinLock(irql);

    Status = STATUS_SUCCESS;

end:
    if (!NT_SUCCESS(Status))
        FsRtlNotifyVolumeEvent(IrpSp->FileObject, FSRTL_VOLUME_LOCK_FAILED);

    return Status;
}

void do_unlock_volume(device_extension* Vcb) {
    KIRQL irql;

    IoAcquireVpbSpinLock(&irql);

    Vcb->locked = false;
    Vcb->Vpb->Flags &= ~VPB_LOCKED;
    Vcb->locked_fileobj = NULL;

    IoReleaseVpbSpinLock(irql);

    if (Vcb->lock_paused_balance)
        KeSetEvent(&Vcb->balance.event, 0, false);
}

static NTSTATUS unlock_volume(device_extension* Vcb, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);

    TRACE("FSCTL_UNLOCK_VOLUME\n");

    if (!Vcb->locked || IrpSp->FileObject != Vcb->locked_fileobj)
        return STATUS_NOT_LOCKED;

    TRACE("unlocking volume\n");

    do_unlock_volume(Vcb);

    FsRtlNotifyVolumeEvent(IrpSp->FileObject, FSRTL_VOLUME_UNLOCK);

    return STATUS_SUCCESS;
}

// Lets go of a volume, so that Windows mounts it again from the disk. Files that are still open keep the old one.
// newvpb is what Windows mounts it on: memory for a VPB, which belongs to this function from here on.
NTSTATUS drop_volume(device_extension* Vcb, PVPB newvpb, PIRP Irp) {
    PDEVICE_OBJECT devobj = Vcb->Vpb->RealDevice;
    PDEVICE_OBJECT voldev = Vcb->devobj;
    NTSTATUS Status = STATUS_SUCCESS;
    KIRQL irql;
    bool free_newvpb = false;

    if (Vcb->Vpb != devobj->Vpb) {
        ExFreePool(newvpb);
        return STATUS_SUCCESS;
    }

    RtlZeroMemory(newvpb, sizeof(VPB));

    ObReferenceObject(devobj);
    ObReferenceObject(voldev);

    InterlockedIncrement(&Vcb->open_files);

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    Vcb->removing = true;

    ExReleaseResourceLite(&Vcb->tree_lock);

    CcWaitForCurrentLazyWriterActivity();

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    drop_fcb_caches(Vcb);

    if (Vcb->need_write && !Vcb->readonly)
        Status = do_write(Vcb, Irp);

    free_trees(Vcb);

    if (!NT_SUCCESS(Status)) {
        ERR("do_write returned %08lx\n", Status);
        ExReleaseResourceLite(&Vcb->tree_lock);
        ExFreePool(newvpb);
        InterlockedDecrement(&Vcb->open_files);
        goto end;
    }

    drop_fcb_caches(Vcb);

    // The volume device belongs to the next mount. This one may stay much longer, for its open files.
    if (Vcb->vde) {
        if (Vcb->vde->mounted_device == voldev)
            Vcb->vde->mounted_device = NULL;

        Vcb->vde = NULL;
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    IoAcquireVpbSpinLock(&irql);

    if (devobj->Vpb->Flags & VPB_MOUNTED) {
        newvpb->Type = IO_TYPE_VPB;
        newvpb->Size = sizeof(VPB);
        newvpb->RealDevice = devobj;
        newvpb->Flags = devobj->Vpb->Flags & VPB_REMOVE_PENDING;

        devobj->Vpb = newvpb;
    } else
        free_newvpb = true;

    IoReleaseVpbSpinLock(irql);

    if (free_newvpb)
        ExFreePool(newvpb);

    if (InterlockedDecrement(&Vcb->open_files) == 0)
        uninit(Vcb);

end:
    ObDereferenceObject(voldev);
    ObDereferenceObject(devobj);

    return Status;
}

static NTSTATUS invalidate_volumes(PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    LUID TcbPrivilege = {SE_TCB_PRIVILEGE, 0};
    NTSTATUS Status;
    HANDLE h;
    PFILE_OBJECT fileobj;
    PDEVICE_OBJECT devobj;
    LIST_ENTRY* le;

    TRACE("FSCTL_INVALIDATE_VOLUMES\n");

    if (!SeSinglePrivilegeCheck(TcbPrivilege, Irp->RequestorMode))
        return STATUS_PRIVILEGE_NOT_HELD;

#if defined(_WIN64)
    if (IoIs32bitProcess(Irp)) {
        if (IrpSp->Parameters.FileSystemControl.InputBufferLength != sizeof(uint32_t))
            return STATUS_INVALID_PARAMETER;

        h = (HANDLE)LongToHandle((*(uint32_t*)Irp->AssociatedIrp.SystemBuffer));
    } else {
#endif
        if (IrpSp->Parameters.FileSystemControl.InputBufferLength != sizeof(HANDLE))
            return STATUS_INVALID_PARAMETER;

        h = *(PHANDLE)Irp->AssociatedIrp.SystemBuffer;
#if defined(_WIN64)
    }
#endif

    Status = ObReferenceObjectByHandle(h, 0, *IoFileObjectType, Irp->RequestorMode, (void**)&fileobj, NULL);

    if (!NT_SUCCESS(Status)) {
        ERR("ObReferenceObjectByHandle returned %08lx\n", Status);
        return Status;
    }

    devobj = fileobj->DeviceObject;

    ExAcquireResourceSharedLite(&global_loading_lock, true);

    le = VcbList.Flink;

    while (le != &VcbList) {
        device_extension* Vcb = CONTAINING_RECORD(le, device_extension, list_entry);

        if (Vcb->Vpb && Vcb->Vpb->RealDevice == devobj) {
            PVPB newvpb;

            // Already going: its last close frees it, maybe at this moment.
            if (Vcb->removing)
                break;

            newvpb = ExAllocatePoolWithTag(NonPagedPool, sizeof(VPB), ALLOC_TAG);
            if (!newvpb) {
                ERR("out of memory\n");
                Status = STATUS_INSUFFICIENT_RESOURCES;
                goto end;
            }

            Status = drop_volume(Vcb, newvpb, Irp);
            if (!NT_SUCCESS(Status))
                goto end;

            break;
        }

        le = le->Flink;
    }

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(&global_loading_lock);

    ObDereferenceObject(fileobj);

    return Status;
}

static NTSTATUS is_volume_dirty(device_extension* Vcb, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    ULONG* volstate;

    if (Irp->AssociatedIrp.SystemBuffer) {
        volstate = Irp->AssociatedIrp.SystemBuffer;
    } else if (Irp->MdlAddress != NULL) {
        volstate = MmGetSystemAddressForMdlSafe(Irp->MdlAddress, LowPagePriority);

        if (!volstate)
            return STATUS_INSUFFICIENT_RESOURCES;
    } else
        return STATUS_INVALID_USER_BUFFER;

    if (IrpSp->Parameters.FileSystemControl.OutputBufferLength < sizeof(ULONG))
        return STATUS_INVALID_PARAMETER;

    *volstate = 0;

    if (IrpSp->FileObject->FsContext != Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    Irp->IoStatus.Information = sizeof(ULONG);

    return STATUS_SUCCESS;
}

static NTSTATUS query_persistent_volume_state(PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    FILE_FS_PERSISTENT_VOLUME_INFORMATION* info = Irp->AssociatedIrp.SystemBuffer;

    if (!info || IrpSp->Parameters.FileSystemControl.InputBufferLength < sizeof(*info) ||
        IrpSp->Parameters.FileSystemControl.OutputBufferLength < sizeof(*info) || info->Version != 1)
        return STATUS_INVALID_PARAMETER;

    info->VolumeFlags = info->FlagMask & PERSISTENT_VOLUME_STATE_SHORT_NAME_CREATION_DISABLED;
    info->Reserved = 0;

    Irp->IoStatus.Information = sizeof(*info);

    return STATUS_SUCCESS;
}

static NTSTATUS get_compression(PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    USHORT* compression;

    TRACE("FSCTL_GET_COMPRESSION\n");

    if (Irp->AssociatedIrp.SystemBuffer) {
        compression = Irp->AssociatedIrp.SystemBuffer;
    } else if (Irp->MdlAddress != NULL) {
        compression = MmGetSystemAddressForMdlSafe(Irp->MdlAddress, LowPagePriority);

        if (!compression)
            return STATUS_INSUFFICIENT_RESOURCES;
    } else
        return STATUS_INVALID_USER_BUFFER;

    if (IrpSp->Parameters.FileSystemControl.OutputBufferLength < sizeof(USHORT))
        return STATUS_INVALID_PARAMETER;

    *compression = COMPRESSION_FORMAT_NONE;

    Irp->IoStatus.Information = sizeof(USHORT);

    return STATUS_SUCCESS;
}

static NTSTATUS set_compression(PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    USHORT* compression;

    TRACE("FSCTL_SET_COMPRESSION\n");

    if (IrpSp->Parameters.FileSystemControl.InputBufferLength < sizeof(USHORT))
        return STATUS_INVALID_PARAMETER;

    compression = Irp->AssociatedIrp.SystemBuffer;

    if (*compression != COMPRESSION_FORMAT_NONE)
        return STATUS_INVALID_PARAMETER;

    return STATUS_SUCCESS;
}

static void update_volumes(device_extension* Vcb) {
    LIST_ENTRY* le;
    volume_device_extension* vde = Vcb->vde;
    pdo_device_extension* pdode = vde->pdode;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    ExAcquireResourceExclusiveLite(&pdode->child_lock, true);

    le = pdode->children.Flink;
    while (le != &pdode->children) {
        volume_child* vc = CONTAINING_RECORD(le, volume_child, list_entry);

        vc->generation = Vcb->superblock.generation - 1;

        le = le->Flink;
    }

    ExReleaseResourceLite(&pdode->child_lock);

    ExReleaseResourceLite(&Vcb->tree_lock);
}

NTSTATUS dismount_volume(device_extension* Vcb, bool shutdown, PIRP Irp) {
    NTSTATUS Status;

    TRACE("FSCTL_DISMOUNT_VOLUME\n");

    if (!(Vcb->Vpb->Flags & VPB_MOUNTED))
        return STATUS_SUCCESS;

    if (!shutdown) {
        if (Vcb->disallow_dismount || Vcb->page_file_count != 0) {
            WARN("attempting to dismount boot volume or one containing a pagefile\n");
            return STATUS_ACCESS_DENIED;
        }

        Status = FsRtlNotifyVolumeEvent(Vcb->root_file, FSRTL_VOLUME_DISMOUNT);
        if (!NT_SUCCESS(Status)) {
            WARN("FsRtlNotifyVolumeEvent returned %08lx\n", Status);
        }
    }

    InterlockedIncrement(&Vcb->open_files);
    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    Vcb->removing = true;

    if (!Vcb->locked) {
        drop_fcb_caches(Vcb);

        if (Vcb->need_write && !Vcb->readonly) {
            Status = do_write(Vcb, Irp);

            if (!NT_SUCCESS(Status))
                ERR("do_write returned %08lx\n", Status);
        }
    }

    free_trees(Vcb);

    if (Vcb->vde) {
        update_volumes(Vcb);
        Vcb->vde->mounted_device = NULL;
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    txf_wait_ends(Vcb);

    // Windows closes some files seconds after their pages are gone. Until then nobody could open the volume again.
    if (!shutdown)
        CcWaitForCurrentLazyWriterActivity();

    if (InterlockedDecrement(&Vcb->open_files) == 0)
        uninit(Vcb);

    return STATUS_SUCCESS;
}

static NTSTATUS is_device_part_of_mounted_btrfs_raid(PDEVICE_OBJECT devobj, PFILE_OBJECT fileobj) {
    NTSTATUS Status;
    ULONG to_read;
    struct btrfs_super_block* sb;
    uint8_t fsuuid[BTRFS_UUID_SIZE], devuuid[BTRFS_UUID_SIZE];
    LIST_ENTRY* le;

    to_read = devobj->SectorSize == 0 ? sizeof(struct btrfs_super_block) : (ULONG)sector_align(sizeof(struct btrfs_super_block), devobj->SectorSize);

    sb = ExAllocatePoolWithTag(PagedPool, to_read, ALLOC_TAG);
    if (!sb) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    Status = sync_read_phys(devobj, fileobj, superblock_addrs[0], to_read, (uint8_t*)sb, true);
    if (!NT_SUCCESS(Status)) {
        ERR("sync_read_phys returned %08lx\n", Status);
        ExFreePool(sb);
        return Status;
    }

    if (sb->magic != BTRFS_MAGIC) {
        TRACE("device is not Btrfs\n");
        ExFreePool(sb);
        return STATUS_SUCCESS;
    }

    if (!find_good_superblock(devobj, fileobj, to_read, sb)) {
        TRACE("device has Btrfs magic, but invalid superblock checksum\n");
        ExFreePool(sb);
        return STATUS_SUCCESS;
    }

    memcpy(fsuuid, sb->fsid, BTRFS_UUID_SIZE);
    memcpy(devuuid, sb->dev_item.uuid, BTRFS_UUID_SIZE);

    ExFreePool(sb);

    ExAcquireResourceSharedLite(&global_loading_lock, true);

    le = VcbList.Flink;

    while (le != &VcbList) {
        device_extension* Vcb = CONTAINING_RECORD(le, device_extension, list_entry);

        if (RtlCompareMemory(&Vcb->superblock.fsid, &fsuuid, BTRFS_UUID_SIZE) == BTRFS_UUID_SIZE) {
            LIST_ENTRY* le2;

            ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

            if (Vcb->superblock.num_devices > 1) {
                le2 = Vcb->devices.Flink;
                while (le2 != &Vcb->devices) {
                    device* dev = CONTAINING_RECORD(le2, device, list_entry);

                    if (RtlCompareMemory(&dev->devitem.uuid, &devuuid, BTRFS_UUID_SIZE) == BTRFS_UUID_SIZE) {
                        ExReleaseResourceLite(&Vcb->tree_lock);
                        ExReleaseResourceLite(&global_loading_lock);
                        return STATUS_DEVICE_NOT_READY;
                    }

                    le2 = le2->Flink;
                }
            }

            ExReleaseResourceLite(&Vcb->tree_lock);
            ExReleaseResourceLite(&global_loading_lock);
            return STATUS_SUCCESS;
        }

        le = le->Flink;
    }

    ExReleaseResourceLite(&global_loading_lock);

    return STATUS_SUCCESS;
}

void trim_whole_device(device* dev) {
    DEVICE_MANAGE_DATA_SET_ATTRIBUTES dmdsa;
    NTSTATUS Status;

    // FIXME - avoid "bootloader area"??

    dmdsa.Size = sizeof(DEVICE_MANAGE_DATA_SET_ATTRIBUTES);
    dmdsa.Action = DeviceDsmAction_Trim;
    dmdsa.Flags = DEVICE_DSM_FLAG_ENTIRE_DATA_SET_RANGE | DEVICE_DSM_FLAG_TRIM_NOT_FS_ALLOCATED;
    dmdsa.ParameterBlockOffset = 0;
    dmdsa.ParameterBlockLength = 0;
    dmdsa.DataSetRangesOffset = 0;
    dmdsa.DataSetRangesLength = 0;

    begin_disk_write();
    Status = dev_ioctl(dev->devobj, IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES, &dmdsa, sizeof(DEVICE_MANAGE_DATA_SET_ATTRIBUTES), NULL, 0, true, NULL);
    end_disk_write();
    if (!NT_SUCCESS(Status))
        WARN("IOCTL_STORAGE_MANAGE_DATA_SET_ATTRIBUTES returned %08lx\n", Status);
}

static NTSTATUS add_device(device_extension* Vcb, PIRP Irp, KPROCESSOR_MODE processor_mode) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    NTSTATUS Status;
    PFILE_OBJECT fileobj, mountmgrfo;
    PDEVICE_OBJECT DeviceObject;
    HANDLE h;
    LIST_ENTRY* le;
    device* dev;
    struct btrfs_dev_item* di;
    uint64_t dev_id, size;
    uint8_t* mb;
    uint64_t* stats;
    UNICODE_STRING mmdevpath, pnp_name, pnp_name2;
    volume_child* vc;
    PDEVICE_OBJECT mountmgr;
    struct btrfs_key searchkey;
    traverse_ptr tp;
    STORAGE_DEVICE_NUMBER sdn;
    volume_device_extension* vde;
    pdo_device_extension* pdode;
    const GUID* pnp_guid;
    GET_LENGTH_INFORMATION gli;

    pnp_name.Buffer = NULL;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), processor_mode))
        return STATUS_PRIVILEGE_NOT_HELD;

    if (Vcb->direct_mount || !Vcb->vde) {
        WARN("not allowing second device to be added to direct-mount device\n");
        return STATUS_NOT_SUPPORTED;
    }

    if (Vcb->readonly) // FIXME - handle adding R/W device to seeding device
        return STATUS_MEDIA_WRITE_PROTECTED;

#if defined(_WIN64)
    if (IoIs32bitProcess(Irp)) {
        if (IrpSp->Parameters.FileSystemControl.InputBufferLength != sizeof(uint32_t))
            return STATUS_INVALID_PARAMETER;

        h = (HANDLE)LongToHandle((*(uint32_t*)Irp->AssociatedIrp.SystemBuffer));
    } else {
#endif
        if (IrpSp->Parameters.FileSystemControl.InputBufferLength != sizeof(HANDLE))
            return STATUS_INVALID_PARAMETER;

        h = *(PHANDLE)Irp->AssociatedIrp.SystemBuffer;
#if defined(_WIN64)
    }
#endif

    Status = ObReferenceObjectByHandle(h, 0, *IoFileObjectType, Irp->RequestorMode, (void**)&fileobj, NULL);

    if (!NT_SUCCESS(Status)) {
        ERR("ObReferenceObjectByHandle returned %08lx\n", Status);
        return Status;
    }

    DeviceObject = fileobj->DeviceObject;

    Status = get_device_pnp_name(DeviceObject, &pnp_name, &pnp_guid);
    if (!NT_SUCCESS(Status)) {
        ERR("get_device_pnp_name returned %08lx\n", Status);
        ObDereferenceObject(fileobj);
        return Status;
    }

    // If this is a disk, we have been handed the PDO, so need to go up to find something we can use
    if (RtlCompareMemory(pnp_guid, &GUID_DEVINTERFACE_DISK, sizeof(GUID)) == sizeof(GUID) && DeviceObject->AttachedDevice)
        DeviceObject = DeviceObject->AttachedDevice;

    Status = dev_ioctl(DeviceObject, IOCTL_DISK_IS_WRITABLE, NULL, 0, NULL, 0, true, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("IOCTL_DISK_IS_WRITABLE returned %08lx\n", Status);
        ObDereferenceObject(fileobj);
        return Status;
    }

    Status = is_device_part_of_mounted_btrfs_raid(DeviceObject, fileobj);
    if (!NT_SUCCESS(Status)) {
        ERR("is_device_part_of_mounted_btrfs_raid returned %08lx\n", Status);
        ObDereferenceObject(fileobj);
        return Status;
    }

    // if disk, check it has no partitions
    if (RtlCompareMemory(pnp_guid, &GUID_DEVINTERFACE_DISK, sizeof(GUID)) == sizeof(GUID)) {
        ULONG dlisize;
        DRIVE_LAYOUT_INFORMATION_EX* dli = NULL;

        dlisize = 0;

        do {
            dlisize += 1024;

            if (dli)
                ExFreePool(dli);

            dli = ExAllocatePoolWithTag(PagedPool, dlisize, ALLOC_TAG);
            if (!dli) {
                ERR("out of memory\n");
                Status = STATUS_INSUFFICIENT_RESOURCES;
                goto end2;
            }

            Status = dev_ioctl(DeviceObject, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, NULL, 0, dli, dlisize, true, NULL);
        } while (Status == STATUS_BUFFER_TOO_SMALL);

        if (NT_SUCCESS(Status) && dli->PartitionCount > 0) {
            ExFreePool(dli);
            ERR("not adding disk which has partitions\n");
            Status = STATUS_DEVICE_NOT_READY;
            goto end2;
        }

        ExFreePool(dli);
    }

    Status = dev_ioctl(DeviceObject, IOCTL_STORAGE_GET_DEVICE_NUMBER, NULL, 0,
                       &sdn, sizeof(STORAGE_DEVICE_NUMBER), true, NULL);
    if (NT_SUCCESS(Status)) {
        if (sdn.DeviceType != FILE_DEVICE_DISK) { // FIXME - accept floppies and CDs?
            WARN("device was not disk\n");
            ObDereferenceObject(fileobj);
            return STATUS_INVALID_PARAMETER;
        }
    } else {
        sdn.DeviceNumber = 0xffffffff;
        sdn.PartitionNumber = 0xffffffff;
    }

    Status = dev_ioctl(DeviceObject, IOCTL_DISK_GET_LENGTH_INFO, NULL, 0,
                        &gli, sizeof(gli), true, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("error reading length information: %08lx\n", Status);
        ObDereferenceObject(fileobj);
        return Status;
    }

    size = gli.Length.QuadPart;

    if (size < 0x100000) {
        ERR("device was not large enough to hold FS (%I64x bytes, need at least 1 MB)\n", size);
        ObDereferenceObject(fileobj);
        return STATUS_INTERNAL_ERROR;
    }

    volume_removal(&pnp_name);

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    if (Vcb->need_write)
        Status = do_write(Vcb, Irp);
    else
        Status = STATUS_SUCCESS;

    free_trees(Vcb);

    if (!NT_SUCCESS(Status)) {
        ERR("do_write returned %08lx\n", Status);
        goto end;
    }

    // The volume can be dropped while the new disk was looked at.
    if (!Vcb->vde) {
        Status = STATUS_VOLUME_DISMOUNTED;
        goto end;
    }

    dev = ExAllocatePoolWithTag(NonPagedPool, sizeof(device), ALLOC_TAG);
    if (!dev) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(dev, sizeof(device));

    dev->devobj = DeviceObject;
    dev->fileobj = fileobj;
    dev->seeding = false;
    init_device(Vcb, dev, true);

    InitializeListHead(&dev->space);

    if (size > 0x100000) { // add disk hole - the first MB is marked as used
        Status = add_space_entry(&dev->space, NULL, 0x100000, size - 0x100000);
        if (!NT_SUCCESS(Status)) {
            ERR("add_space_entry returned %08lx\n", Status);
            goto end;
        }
    }

    dev_id = 0;

    le = Vcb->devices.Flink;
    while (le != &Vcb->devices) {
        device* dev2 = CONTAINING_RECORD(le, device, list_entry);

        if (dev2->devitem.devid > dev_id)
            dev_id = dev2->devitem.devid;

        le = le->Flink;
    }

    dev_id++;

    dev->devitem.devid = dev_id;
    dev->devitem.total_bytes = size;
    dev->devitem.bytes_used = 0;
    dev->devitem.io_align = Vcb->superblock.sectorsize;
    dev->devitem.io_width = Vcb->superblock.sectorsize;
    dev->devitem.sector_size = Vcb->superblock.sectorsize;
    dev->devitem.type = 0;
    dev->devitem.generation = 0;
    dev->devitem.start_offset = 0;
    dev->devitem.dev_group = 0;
    dev->devitem.seek_speed = 0;
    dev->devitem.bandwidth = 0;
    get_uuid(dev->devitem.uuid);
    memcpy(dev->devitem.fsid, Vcb->superblock.fsid, BTRFS_UUID_SIZE);

    di = ExAllocatePoolWithTag(PagedPool, sizeof(struct btrfs_dev_item), ALLOC_TAG);
    if (!di) {
        ERR("out of memory\n");
        goto end;
    }

    RtlCopyMemory(di, &dev->devitem, sizeof(struct btrfs_dev_item));

    Status = insert_tree_item(Vcb, Vcb->chunk_root, 1, BTRFS_DEV_ITEM_KEY, di->devid, di, sizeof(struct btrfs_dev_item), NULL, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("insert_tree_item returned %08lx\n", Status);
        ExFreePool(di);
        goto end;
    }

    // add stats entry to dev tree
    stats = ExAllocatePoolWithTag(PagedPool, sizeof(uint64_t) * 5, ALLOC_TAG);
    if (!stats) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(stats, sizeof(uint64_t) * 5);

    searchkey.objectid = 0;
    searchkey.type = BTRFS_PERSISTENT_ITEM_KEY;
    searchkey.offset = di->devid;

    Status = find_item(Vcb, Vcb->dev_root, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("error - find_item returned %08lx\n", Status);
        ExFreePool(stats);
        goto end;
    }

    if (!keycmp(tp.item->key, searchkey)) {
        Status = delete_tree_item(Vcb, &tp);
        if (!NT_SUCCESS(Status)) {
            ERR("delete_tree_item returned %08lx\n", Status);
            ExFreePool(stats);
            goto end;
        }
    }

    Status = insert_tree_item(Vcb, Vcb->dev_root, 0, BTRFS_PERSISTENT_ITEM_KEY, di->devid, stats, sizeof(uint64_t) * 5, NULL, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("insert_tree_item returned %08lx\n", Status);
        ExFreePool(stats);
        goto end;
    }

    if (dev->trim && !dev->readonly && !Vcb->options.no_trim)
        trim_whole_device(dev);

    // We clear the first megabyte of the device, so Windows doesn't identify it as another FS
    mb = ExAllocatePoolWithTag(PagedPool, 0x100000, ALLOC_TAG);
    if (!mb) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(mb, 0x100000);

    Status = write_data_phys(dev, 0, mb, 0x100000);
    if (!NT_SUCCESS(Status)) {
        ERR("write_data_phys returned %08lx\n", Status);
        ExFreePool(mb);
        goto end;
    }

    ExFreePool(mb);

    vde = Vcb->vde;
    pdode = vde->pdode;

    vc = ExAllocatePoolWithTag(NonPagedPool, sizeof(volume_child), ALLOC_TAG);
    if (!vc) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    memcpy(vc->uuid, dev->devitem.uuid, BTRFS_UUID_SIZE);
    vc->devid = dev_id;
    vc->generation = Vcb->superblock.generation;
    vc->devobj = DeviceObject;
    vc->fileobj = fileobj;
    vc->notification_entry = NULL;
    vc->boot_volume = false;

    Status = IoRegisterPlugPlayNotification(EventCategoryTargetDeviceChange, 0, fileobj,
                                            drvobj, pnp_removal, vde->pdode, &vc->notification_entry);
    if (!NT_SUCCESS(Status))
        WARN("IoRegisterPlugPlayNotification returned %08lx\n", Status);

    pnp_name2 = pnp_name;

    if (pnp_name.Length > 4 * sizeof(WCHAR) && pnp_name.Buffer[0] == '\\' && (pnp_name.Buffer[1] == '\\' || pnp_name.Buffer[1] == '?') &&
        pnp_name.Buffer[2] == '?' && pnp_name.Buffer[3] == '\\') {
        pnp_name2.Buffer = &pnp_name2.Buffer[3];
        pnp_name2.Length -= 3 * sizeof(WCHAR);
        pnp_name2.MaximumLength -= 3 * sizeof(WCHAR);
    }

    vc->pnp_name.Length = vc->pnp_name.MaximumLength = pnp_name2.Length;

    if (pnp_name2.Length == 0)
        vc->pnp_name.Buffer = NULL;
    else {
        vc->pnp_name.Buffer = ExAllocatePoolWithTag(PagedPool, pnp_name2.Length, ALLOC_TAG);
        if (!vc->pnp_name.Buffer) {
            ERR("out of memory\n");
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlCopyMemory(vc->pnp_name.Buffer, pnp_name2.Buffer, pnp_name2.Length);
    }

    vc->size = size;
    vc->seeding = false;
    vc->disk_num = sdn.DeviceNumber;
    vc->part_num = sdn.PartitionNumber;
    vc->had_drive_letter = false;

    ExAcquireResourceExclusiveLite(&pdode->child_lock, true);
    InsertTailList(&pdode->children, &vc->list_entry);
    pdode->num_children++;
    pdode->children_loaded++;
    ExReleaseResourceLite(&pdode->child_lock);

    RtlInitUnicodeString(&mmdevpath, MOUNTMGR_DEVICE_NAME);
    Status = IoGetDeviceObjectPointer(&mmdevpath, FILE_READ_ATTRIBUTES, &mountmgrfo, &mountmgr);
    if (!NT_SUCCESS(Status))
        ERR("IoGetDeviceObjectPointer returned %08lx\n", Status);
    else {
        Status = remove_drive_letter(mountmgr, &pnp_name);
        if (!NT_SUCCESS(Status) && Status != STATUS_NOT_FOUND)
            WARN("remove_drive_letter returned %08lx\n", Status);

        vc->had_drive_letter = NT_SUCCESS(Status);

        ObDereferenceObject(mountmgrfo);
    }

    Vcb->superblock.num_devices++;
    Vcb->superblock.total_bytes += size;
    Vcb->devices_loaded++;
    begin_disk_write();
    InsertTailList(&Vcb->devices, &dev->list_entry);
    end_disk_write();

    // FIXME - send notification that volume size has increased

    ObReferenceObject(DeviceObject); // for Vcb

    Status = do_write(Vcb, Irp);
    if (!NT_SUCCESS(Status))
        ERR("do_write returned %08lx\n", Status);

    ObReferenceObject(fileobj);

end:
    free_trees(Vcb);

    ExReleaseResourceLite(&Vcb->tree_lock);

end2:
    ObDereferenceObject(fileobj);

    if (pnp_name.Buffer)
        ExFreePool(pnp_name.Buffer);

    if (NT_SUCCESS(Status))
        FsRtlNotifyVolumeEvent(Vcb->root_file, FSRTL_VOLUME_CHANGE_SIZE);

    return Status;
}

static NTSTATUS allow_extended_dasd_io(device_extension* Vcb, PFILE_OBJECT FileObject) {
    fcb* fcb;
    ccb* ccb;

    TRACE("FSCTL_ALLOW_EXTENDED_DASD_IO\n");

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (!fcb)
        return STATUS_INVALID_PARAMETER;

    if (fcb != Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    if (!ccb)
        return STATUS_INVALID_PARAMETER;

    ccb->allow_extended_dasd_io = true;

    return STATUS_SUCCESS;
}

static NTSTATUS query_uuid(device_extension* Vcb, void* data, ULONG length) {
    if (length < BTRFS_UUID_SIZE)
        return STATUS_BUFFER_OVERFLOW;

    RtlCopyMemory(data, &Vcb->superblock.fsid, BTRFS_UUID_SIZE);

    return STATUS_SUCCESS;
}

static NTSTATUS reset_stats(device_extension* Vcb, void* data, ULONG length, KPROCESSOR_MODE processor_mode) {
    uint64_t devid;
    NTSTATUS Status;
    LIST_ENTRY* le;

    if (length < sizeof(uint64_t))
        return STATUS_INVALID_PARAMETER;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), processor_mode))
        return STATUS_PRIVILEGE_NOT_HELD;

    devid = *((uint64_t*)data);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    le = Vcb->devices.Flink;

    while (le != &Vcb->devices) {
        device* dev = CONTAINING_RECORD(le, device, list_entry);

        if (dev->devitem.devid == devid) {
            RtlZeroMemory(dev->stats, sizeof(uint64_t) * 5);
            dev->stats_changed = true;
            Vcb->stats_changed = true;
            Vcb->need_write = true;
            Status = STATUS_SUCCESS;
            goto end;
        }

        le = le->Flink;
    }

    WARN("device %I64x not found\n", devid);
    Status = STATUS_INVALID_PARAMETER;

end:
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS get_integrity_information(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen) {
    FSCTL_GET_INTEGRITY_INFORMATION_BUFFER* fgiib = (FSCTL_GET_INTEGRITY_INFORMATION_BUFFER*)data;

    TRACE("FSCTL_GET_INTEGRITY_INFORMATION\n");

    // STUB

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    if (!data || datalen < sizeof(FSCTL_GET_INTEGRITY_INFORMATION_BUFFER))
        return STATUS_INVALID_PARAMETER;

    fgiib->ChecksumAlgorithm = 0;
    fgiib->Reserved = 0;
    fgiib->Flags = 0;
    fgiib->ChecksumChunkSizeInBytes = Vcb->superblock.sectorsize;
    fgiib->ClusterSizeInBytes = Vcb->superblock.sectorsize;

    return STATUS_SUCCESS;
}

static NTSTATUS set_integrity_information(PFILE_OBJECT FileObject, void* data, ULONG datalen) {
    TRACE("FSCTL_SET_INTEGRITY_INFORMATION\n");

    // STUB

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    if (!data || datalen < sizeof(FSCTL_SET_INTEGRITY_INFORMATION_BUFFER))
        return STATUS_INVALID_PARAMETER;

    return STATUS_SUCCESS;
}

bool fcb_is_inline(fcb* fcb) {
    LIST_ENTRY* le;

    le = fcb->extents.Flink;
    while (le != &fcb->extents) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);

        if (!ext->ignore)
            return ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE;

        le = le->Flink;
    }

    return false;
}

static NTSTATUS duplicate_extents(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, PIRP Irp) {
    DUPLICATE_EXTENTS_DATA* ded = (DUPLICATE_EXTENTS_DATA*)data;
    fcb *fcb = FileObject ? FileObject->FsContext : NULL, *sourcefcb;
    ccb *ccb = FileObject ? FileObject->FsContext2 : NULL, *sourceccb;
    NTSTATUS Status;
    PFILE_OBJECT sourcefo;
    uint64_t sourcelen, nbytes = 0;
    LIST_ENTRY rollback, *le, newexts;
    LARGE_INTEGER time;
    struct btrfs_timespec now;
    bool make_inline;
    HANDLE file_handle;

    if (!ded || datalen < sizeof(DUPLICATE_EXTENTS_DATA))
        return STATUS_BUFFER_TOO_SMALL;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    if (ded->ByteCount.QuadPart == 0)
        return STATUS_SUCCESS;

    if (!fcb || !ccb || fcb == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    if (is_subvol_readonly(fcb->subvol, Irp))
        return STATUS_ACCESS_DENIED;

    if (Irp->RequestorMode == UserMode && !(ccb->access & FILE_WRITE_DATA)) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (!fcb->ads && fcb->type != BTRFS_FT_REG_FILE && fcb->type != BTRFS_FT_SYMLINK)
        return STATUS_INVALID_PARAMETER;

    // The VFS doesn't translate the HANDLE for us. Called from 32-bit userspace,
    // we're given a 32-bit HANDLE followed by 32 bits of padding.
#ifdef _WIN64
    if (IoIs32bitProcess(Irp))
        file_handle = LongToHandle(((DUPLICATE_EXTENTS_DATA32*)data)->FileHandle);
    else
#endif
        file_handle = ded->FileHandle;

    Status = ObReferenceObjectByHandle(file_handle, 0, *IoFileObjectType, Irp->RequestorMode, (void**)&sourcefo, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("ObReferenceObjectByHandle returned %08lx\n", Status);
        return Status;
    }

    if (sourcefo->DeviceObject != FileObject->DeviceObject) {
        WARN("source and destination are on different volumes\n");
        ObDereferenceObject(sourcefo);
        return STATUS_INVALID_PARAMETER;
    }

    sourcefcb = sourcefo->FsContext;
    sourceccb = sourcefo->FsContext2;

    if (!sourcefcb || !sourceccb || sourcefcb == Vcb->volume_fcb) {
        ObDereferenceObject(sourcefo);
        return STATUS_INVALID_PARAMETER;
    }

    if (!sourcefcb->ads && !fcb->ads) {
        if ((ded->SourceFileOffset.QuadPart & (Vcb->superblock.sectorsize - 1)) || (ded->TargetFileOffset.QuadPart & (Vcb->superblock.sectorsize - 1))) {
            ObDereferenceObject(sourcefo);
            return STATUS_INVALID_PARAMETER;
        }

        if (ded->ByteCount.QuadPart & (Vcb->superblock.sectorsize - 1)) {
            ObDereferenceObject(sourcefo);
            return STATUS_INVALID_PARAMETER;
        }
    }

    if (Irp->RequestorMode == UserMode && (!(sourceccb->access & FILE_READ_DATA) || !(sourceccb->access & FILE_READ_ATTRIBUTES))) {
        WARN("insufficient privileges\n");
        ObDereferenceObject(sourcefo);
        return STATUS_ACCESS_DENIED;
    }

    if (!sourcefcb->ads && sourcefcb->type != BTRFS_FT_REG_FILE && sourcefcb->type != BTRFS_FT_SYMLINK) {
        ObDereferenceObject(sourcefo);
        return STATUS_INVALID_PARAMETER;
    }

    sourcelen = sourcefcb->ads ? sourcefcb->adsdata.Length : sourcefcb->inode_item.size;

    if (sector_align(sourcelen, Vcb->superblock.sectorsize) < (uint64_t)ded->SourceFileOffset.QuadPart + (uint64_t)ded->ByteCount.QuadPart) {
        ObDereferenceObject(sourcefo);
        return STATUS_NOT_SUPPORTED;
    }

    if (fcb == sourcefcb &&
        ((ded->SourceFileOffset.QuadPart >= ded->TargetFileOffset.QuadPart && ded->SourceFileOffset.QuadPart < ded->TargetFileOffset.QuadPart + ded->ByteCount.QuadPart) ||
        (ded->TargetFileOffset.QuadPart >= ded->SourceFileOffset.QuadPart && ded->TargetFileOffset.QuadPart < ded->SourceFileOffset.QuadPart + ded->ByteCount.QuadPart))) {
        WARN("source and destination are the same, and the ranges overlap\n");
        ObDereferenceObject(sourcefo);
        return STATUS_INVALID_PARAMETER;
    }

    // fail if nocsum flag set on one file but not the other
    if (!fcb->ads && !sourcefcb->ads && (fcb->inode_item.flags & BTRFS_INODE_NODATASUM) != (sourcefcb->inode_item.flags & BTRFS_INODE_NODATASUM)) {
        ObDereferenceObject(sourcefo);
        return STATUS_INVALID_PARAMETER;
    }

    InitializeListHead(&rollback);
    InitializeListHead(&newexts);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    // Always in the same order: two programs that copy between two files the other way round would wait for each other.
    if (fcb != sourcefcb && (uintptr_t)sourcefcb < (uintptr_t)fcb)
        ExAcquireResourceSharedLite(sourcefcb->Header.Resource, true);

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb != sourcefcb && (uintptr_t)sourcefcb > (uintptr_t)fcb)
        ExAcquireResourceSharedLite(sourcefcb->Header.Resource, true);

    if (!FsRtlFastCheckLockForWrite(&fcb->lock, &ded->TargetFileOffset, &ded->ByteCount, 0, FileObject, PsGetCurrentProcess())) {
        Status = STATUS_FILE_LOCK_CONFLICT;
        goto end;
    }

    if (!FsRtlFastCheckLockForRead(&sourcefcb->lock, &ded->SourceFileOffset, &ded->ByteCount, 0, FileObject, PsGetCurrentProcess())) {
        Status = STATUS_FILE_LOCK_CONFLICT;
        goto end;
    }

    if (!scan_lets_go(fcb, ded->TargetFileOffset.QuadPart, ded->ByteCount.QuadPart)) {
        Status = STATUS_PURGE_FAILED;
        goto end;
    }

    make_inline = fcb->ads ? false : (fcb->inode_item.size <= Vcb->options.max_inline || fcb_is_inline(fcb));

    if (fcb->ads || sourcefcb->ads || make_inline || fcb_is_inline(sourcefcb)) {
        uint8_t* data2;
        ULONG bytes_read, dataoff, datalen2, to_read;

        if (make_inline) {
            if ((uint64_t)ded->TargetFileOffset.QuadPart > (uint64_t)fcb->inode_item.size) {
                Status = STATUS_INVALID_PARAMETER;
                goto end;
            }

            dataoff = (ULONG)ded->TargetFileOffset.QuadPart;
            datalen2 = (ULONG)fcb->inode_item.size;
        } else if (fcb->ads) {
            dataoff = 0;
            datalen2 = (ULONG)ded->ByteCount.QuadPart;
        } else {
            dataoff = ded->TargetFileOffset.QuadPart & (Vcb->superblock.sectorsize - 1);
            datalen2 = (ULONG)sector_align(ded->ByteCount.QuadPart + dataoff, Vcb->superblock.sectorsize);
        }

        data2 = ExAllocatePoolWithTag(PagedPool, datalen2, ALLOC_TAG);
        if (!data2) {
            ERR("out of memory\n");
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        if (dataoff > 0) {
            if (make_inline)
                Status = read_file(fcb, data2, 0, datalen2, NULL, Irp);
            else
                Status = read_file(fcb, data2, ded->TargetFileOffset.QuadPart - dataoff, dataoff, NULL, Irp);

            if (!NT_SUCCESS(Status)) {
                ERR("read_file returned %08lx\n", Status);
                ExFreePool(data2);
                goto end;
            }
        }

        to_read = (ULONG)min((uint64_t)ded->ByteCount.QuadPart, (uint64_t)(datalen2 - dataoff));

        if (sourcefcb->ads) {
            Status = read_stream(sourcefcb, data2 + dataoff, ded->SourceFileOffset.QuadPart,
                                 to_read, &bytes_read);
            if (!NT_SUCCESS(Status)) {
                ERR("read_stream returned %08lx\n", Status);
                ExFreePool(data2);
                goto end;
            }
        } else {
            Status = read_file(sourcefcb, data2 + dataoff, ded->SourceFileOffset.QuadPart,
                               to_read, &bytes_read, Irp);
            if (!NT_SUCCESS(Status)) {
                ERR("read_file returned %08lx\n", Status);
                ExFreePool(data2);
                goto end;
            }
        }

        if (dataoff + bytes_read < datalen2)
            RtlZeroMemory(data2 + dataoff + bytes_read, datalen2 - dataoff - bytes_read);

        if (fcb->ads) {
            if ((uint64_t)ded->TargetFileOffset.QuadPart < fcb->adsdata.Length) {
                RtlCopyMemory(&fcb->adsdata.Buffer[ded->TargetFileOffset.QuadPart], data2,
                              (USHORT)min((uint64_t)ded->ByteCount.QuadPart, (uint64_t)(fcb->adsdata.Length - ded->TargetFileOffset.QuadPart)));
            }
        } else if (make_inline) {
            uint8_t compress_type;
            unsigned int inline_len;
            struct btrfs_file_extent_item* ed;

            Status = excise_extents(Vcb, fcb, 0, WHOLE_FILE, Irp, &rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("excise_extents returned %08lx\n", Status);
                ExFreePool(data2);
                goto end;
            }

            ed = ExAllocatePoolWithTag(PagedPool, offsetof(struct btrfs_file_extent_item, disk_bytenr) + datalen2,
                                       ALLOC_TAG);
            if (!ed) {
                ERR("out of memory\n");
                ExFreePool(data2);
                Status = STATUS_INSUFFICIENT_RESOURCES;
                goto end;
            }

            RtlCopyMemory(&ed->disk_bytenr, data2, datalen2);

            if (write_fcb_compressed(fcb)) {
                Status = compress_inline(fcb, (uint8_t*)ed + offsetof(struct btrfs_file_extent_item, disk_bytenr),
                                         datalen2, &compress_type, &inline_len);
                if (!NT_SUCCESS(Status)) {
                    ERR("compress_inline returned %08lx\n", Status);
                    ExFreePool(ed);
                    ExFreePool(data2);
                    goto end;
                }
            } else {
                compress_type = BTRFS_COMPRESS_NONE;
                inline_len = datalen2;
            }

            ed->generation = Vcb->superblock.generation;
            ed->ram_bytes = fcb->inode_item.size;
            ed->compression = compress_type;
            ed->encryption = 0;
            ed->other_encoding = 0;
            ed->type = BTRFS_FILE_EXTENT_INLINE;

            Status = add_extent_to_fcb(fcb, 0, ed,
                                       offsetof(struct btrfs_file_extent_item, disk_bytenr) + inline_len,
                                       false, NULL, &rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("add_extent_to_fcb returned %08lx\n", Status);
                ExFreePool(ed);
                ExFreePool(data2);
                goto end;
            }

            ExFreePool(ed);

            fcb->inode_item.nbytes += datalen2;
        } else {
            uint64_t start = ded->TargetFileOffset.QuadPart - (ded->TargetFileOffset.QuadPart & (Vcb->superblock.sectorsize - 1));

            Status = do_write_file(fcb, start, start + datalen2, data2, Irp, false, 0, &rollback);
            if (!NT_SUCCESS(Status)) {
                ERR("do_write_file returned %08lx\n", Status);
                ExFreePool(data2);
                goto end;
            }
        }

        ExFreePool(data2);
    } else {
        LIST_ENTRY* lastextle;

        le = sourcefcb->extents.Flink;
        while (le != &sourcefcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (!ext->ignore) {
                if (ext->offset >= (uint64_t)ded->SourceFileOffset.QuadPart + (uint64_t)ded->ByteCount.QuadPart)
                    break;

                if (ext->extent_data.type != BTRFS_FILE_EXTENT_INLINE) {
                    ULONG extlen = offsetof(extent, extent_data) + sizeof(struct btrfs_file_extent_item);
                    extent* ext2;
                    chunk* c;

                    if (ext->offset + ext->extent_data.num_bytes <= (uint64_t)ded->SourceFileOffset.QuadPart) {
                        le = le->Flink;
                        continue;
                    }

                    ext2 = ExAllocatePoolWithTag(PagedPool, extlen, ALLOC_TAG);
                    if (!ext2) {
                        ERR("out of memory\n");
                        Status = STATUS_INSUFFICIENT_RESOURCES;
                        goto end;
                    }

                    if (ext->offset < (uint64_t)ded->SourceFileOffset.QuadPart)
                        ext2->offset = ded->TargetFileOffset.QuadPart;
                    else
                        ext2->offset = ext->offset - ded->SourceFileOffset.QuadPart + ded->TargetFileOffset.QuadPart;

                    ext2->datalen = sizeof(struct btrfs_file_extent_item);
                    ext2->unique = false;
                    ext2->ignore = false;
                    ext2->inserted = true;
                    ext2->ondisk = ext2->indexed = ext2->dead = ext2->csum_saved = false;
                    ext2->changed.Flink = NULL;

                    ext2->extent_data.generation = Vcb->superblock.generation;
                    ext2->extent_data.ram_bytes = ext->extent_data.ram_bytes;
                    ext2->extent_data.compression = ext->extent_data.compression;
                    ext2->extent_data.encryption = ext->extent_data.encryption;
                    ext2->extent_data.other_encoding = ext->extent_data.other_encoding;
                    ext2->extent_data.type = ext->extent_data.type;

                    ext2->extent_data.disk_bytenr = ext->extent_data.disk_bytenr;
                    ext2->extent_data.disk_num_bytes = ext->extent_data.disk_num_bytes;

                    if (ext->offset < (uint64_t)ded->SourceFileOffset.QuadPart) {
                        ext2->extent_data.offset = ext->extent_data.offset + ded->SourceFileOffset.QuadPart - ext->offset;
                        ext2->extent_data.num_bytes = min((uint64_t)ded->ByteCount.QuadPart, ext->extent_data.num_bytes + ext->offset - ded->SourceFileOffset.QuadPart);
                    } else {
                        ext2->extent_data.offset = ext->extent_data.offset;
                        ext2->extent_data.num_bytes = min(ded->SourceFileOffset.QuadPart + ded->ByteCount.QuadPart - ext->offset, ext->extent_data.num_bytes);
                    }

                    if (ext->csum) {
                        if (ext->extent_data.compression == BTRFS_COMPRESS_NONE) {
                            ext2->csum = ExAllocatePoolWithTag(PagedPool, (ULONG)((ext2->extent_data.num_bytes * Vcb->csum_size) >> Vcb->sector_shift), ALLOC_TAG);
                            if (!ext2->csum) {
                                ERR("out of memory\n");
                                Status = STATUS_INSUFFICIENT_RESOURCES;
                                ExFreePool(ext2);
                                goto end;
                            }

                            RtlCopyMemory(ext2->csum, (uint8_t*)ext->csum + (((ext2->extent_data.offset - ext->extent_data.offset) * Vcb->csum_size) >> Vcb->sector_shift),
                                          (ULONG)((ext2->extent_data.num_bytes * Vcb->csum_size) >> Vcb->sector_shift));
                        } else {
                            ext2->csum = ExAllocatePoolWithTag(PagedPool, (ULONG)((ext2->extent_data.disk_num_bytes * Vcb->csum_size) >> Vcb->sector_shift), ALLOC_TAG);
                            if (!ext2->csum) {
                                ERR("out of memory\n");
                                Status = STATUS_INSUFFICIENT_RESOURCES;
                                ExFreePool(ext2);
                                goto end;
                            }

                            RtlCopyMemory(ext2->csum, ext->csum, (ULONG)((ext->extent_data.disk_num_bytes * Vcb->csum_size) >> Vcb->sector_shift));
                        }
                    } else
                        ext2->csum = NULL;

                    InsertTailList(&newexts, &ext2->list_entry);

                    c = get_chunk_from_address(Vcb, ext->extent_data.disk_bytenr);
                    if (!c) {
                        ERR("get_chunk_from_address(%I64x) failed\n", ext->extent_data.disk_bytenr);
                        Status = STATUS_INTERNAL_ERROR;
                        goto end;
                    }

                    Status = update_changed_extent_ref(Vcb, c, ext->extent_data.disk_bytenr,
                                                       ext->extent_data.disk_num_bytes,
                                                       fcb->subvol->id, fcb->inode,
                                                       ext2->offset - ext2->extent_data.offset,
                                                       1, fcb->inode_item.flags & BTRFS_INODE_NODATASUM,
                                                       false, Irp, &rollback);
                    if (!NT_SUCCESS(Status)) {
                        ERR("update_changed_extent_ref returned %08lx\n", Status);
                        goto end;
                    }

                    nbytes += ext2->extent_data.num_bytes;
                }
            }

            le = le->Flink;
        }

        Status = excise_extents(Vcb, fcb, ded->TargetFileOffset.QuadPart, ded->TargetFileOffset.QuadPart + ded->ByteCount.QuadPart, Irp, &rollback);
        if (!NT_SUCCESS(Status)) {
            ERR("excise_extents returned %08lx\n", Status);

            while (!IsListEmpty(&newexts)) {
                extent* ext = CONTAINING_RECORD(RemoveHeadList(&newexts), extent, list_entry);
                ExFreePool(ext);
            }

            goto end;
        }

        // clear unique flags in source fcb
        le = sourcefcb->extents.Flink;
        while (le != &sourcefcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (!ext->ignore && ext->unique && (ext->extent_data.type == BTRFS_FILE_EXTENT_REG || ext->extent_data.type == BTRFS_FILE_EXTENT_PREALLOC)) {
                LIST_ENTRY* le2;

                le2 = newexts.Flink;
                while (le2 != &newexts) {
                    extent* ext2 = CONTAINING_RECORD(le2, extent, list_entry);

                    if (ext2->extent_data.type == BTRFS_FILE_EXTENT_REG || ext2->extent_data.type == BTRFS_FILE_EXTENT_PREALLOC) {
                        if (ext2->extent_data.disk_bytenr == ext->extent_data.disk_bytenr && ext2->extent_data.disk_num_bytes == ext->extent_data.disk_num_bytes) {
                            ext->unique = false;
                            break;
                        }
                    }

                    le2 = le2->Flink;
                }
            }

            le = le->Flink;
        }

        lastextle = &fcb->extents;
        while (!IsListEmpty(&newexts)) {
            extent* ext = CONTAINING_RECORD(RemoveHeadList(&newexts), extent, list_entry);

            add_extent(fcb, lastextle, ext);
            lastextle = &ext->list_entry;
        }
    }

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    if (fcb->ads) {
        ccb->fileref->parent->fcb->inode_item.sequence++;

        if (!ccb->user_set_change_time)
            ccb->fileref->parent->fcb->inode_item.ctime = now;

        ccb->fileref->parent->fcb->inode_item_changed = true;
        mark_fcb_dirty(ccb->fileref->parent->fcb);
    } else {
        purge_kernel_eas(fcb);
        fcb->inode_item.nbytes += nbytes;
        fcb->inode_item.sequence++;

        if (!ccb->user_set_change_time)
            fcb->inode_item.ctime = now;

        if (!ccb->user_set_write_time) {
            fcb->inode_item.mtime = now;
            queue_notification_fcb(ccb->fileref, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_ACTION_MODIFIED, NULL);
        }

        fcb->inode_item_changed = true;
        fcb->extents_changed = true;
        fcb->rewrite_extents = true;
    }

    mark_fcb_dirty(fcb);

    if (FileObject->SectionObjectPointer->DataSectionObject)
        CcPurgeCacheSection(FileObject->SectionObjectPointer, &ded->TargetFileOffset, (ULONG)ded->ByteCount.QuadPart, false);

    Status = STATUS_SUCCESS;

end:
    ObDereferenceObject(sourcefo);

    if (NT_SUCCESS(Status))
        clear_rollback(&rollback);
    else
        do_rollback(Vcb, &rollback);

    if (fcb != sourcefcb)
        ExReleaseResourceLite(sourcefcb->Header.Resource);

    ExReleaseResourceLite(fcb->Header.Resource);

    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS check_inode_used(_In_ _Requires_exclusive_lock_held_(_Curr_->tree_lock) device_extension* Vcb,
                                 _In_ root* subvol, _In_ uint64_t inode, _In_ uint32_t hash, _In_opt_ PIRP Irp) {
    struct btrfs_key searchkey;
    traverse_ptr tp;
    NTSTATUS Status;
    uint8_t c = hash >> 24;

    if (subvol->fcbs_ptrs[c]) {
        LIST_ENTRY* le = subvol->fcbs_ptrs[c];

        while (le != &subvol->fcbs) {
            struct _fcb* fcb2 = CONTAINING_RECORD(le, struct _fcb, list_entry);

            if (fcb2->inode == inode)
                return STATUS_SUCCESS;
            else if (fcb2->hash > hash)
                break;

            le = le->Flink;
        }
    }

    searchkey.objectid = inode;
    searchkey.type = BTRFS_INODE_ITEM_KEY;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(Vcb, subvol, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status)) {
        ERR("find_item returned %08lx\n", Status);
        return Status;
    }

    if (tp.item->key.objectid == searchkey.objectid && tp.item->key.type == searchkey.type)
        return STATUS_SUCCESS;

    return STATUS_NOT_FOUND;
}

static NTSTATUS mknod(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, PIRP Irp) {
    NTSTATUS Status;
    btrfs_mknod* bmn;
    fcb *parfcb, *fcb;
    ccb* parccb;
    file_ref *parfileref, *fileref;
    UNICODE_STRING name;
    root* subvol;
    uint64_t inode;
    dir_child* dc;
    LARGE_INTEGER time;
    struct btrfs_timespec now;
    ANSI_STRING utf8;
    ULONG len;
    SECURITY_SUBJECT_CONTEXT subjcont;
    PSID owner;
    BOOLEAN defaulted;

    TRACE("(%p, %p, %p, %lu)\n", Vcb, FileObject, data, datalen);

    if (!FileObject || !FileObject->FsContext || !FileObject->FsContext2 || FileObject->FsContext == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    parfcb = FileObject->FsContext;

    if (parfcb->type != BTRFS_FT_DIR) {
        WARN("trying to create file in something other than a directory\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (is_subvol_readonly(parfcb->subvol, Irp))
        return STATUS_ACCESS_DENIED;

    parccb = FileObject->FsContext2;
    parfileref = parccb->fileref;

    if (!parfileref)
        return STATUS_INVALID_PARAMETER;

    if (datalen < sizeof(btrfs_mknod))
        return STATUS_INVALID_PARAMETER;

    bmn = (btrfs_mknod*)data;

    if (datalen < offsetof(btrfs_mknod, name[0]) + bmn->namelen || bmn->namelen < sizeof(WCHAR))
        return STATUS_INVALID_PARAMETER;

    if (bmn->type == BTRFS_FT_UNKNOWN || bmn->type > BTRFS_FT_SYMLINK)
        return STATUS_INVALID_PARAMETER;

    if ((bmn->type == BTRFS_FT_DIR && !(parccb->access & FILE_ADD_SUBDIRECTORY)) ||
        (bmn->type != BTRFS_FT_DIR && !(parccb->access & FILE_ADD_FILE))) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    if (bmn->inode != 0) {
        if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), Irp->RequestorMode))
            return STATUS_PRIVILEGE_NOT_HELD;

        if (bmn->inode < BTRFS_FIRST_FREE_OBJECTID || bmn->inode > BTRFS_LAST_FREE_OBJECTID)
            return STATUS_INVALID_PARAMETER;
    }

    // As mknod in Linux, a device is for root. A symbolic link here is one for Windows too.
    if ((bmn->type == BTRFS_FT_BLKDEV || bmn->type == BTRFS_FT_CHRDEV) && !linux_root(Irp->RequestorMode))
        return STATUS_ACCESS_DENIED;

    if (bmn->type == BTRFS_FT_SYMLINK && !may_make_symlink(Irp->RequestorMode))
        return STATUS_PRIVILEGE_NOT_HELD;

    name.Buffer = bmn->name;
    name.Length = name.MaximumLength = bmn->namelen;

    // The same names as a new file or subvolume may have: no \\, no stream, no "." or "..".
    Status = check_file_name_valid(&name, false, false);
    if (!NT_SUCCESS(Status))
        return Status;

    if (txf_reserved(parfileref, &name))
        return STATUS_ACCESS_DENIED;

    Status = utf16_to_utf8(NULL, 0, &len, bmn->name, bmn->namelen);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 returned %08lx\n", Status);
        return Status;
    }

    if (len == 0) {
        ERR("utf16_to_utf8 returned a length of 0\n");
        return STATUS_INTERNAL_ERROR;
    }

    if (len > 0xffff) {
        ERR("len was too long (%lx)\n", len);
        return STATUS_INVALID_PARAMETER;
    }

    utf8.MaximumLength = utf8.Length = (USHORT)len;
    utf8.Buffer = ExAllocatePoolWithTag(PagedPool, utf8.MaximumLength, ALLOC_TAG);

    if (!utf8.Buffer) {
        ERR("out of memory\n");
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    Status = utf16_to_utf8(utf8.Buffer, len, &len, bmn->name, bmn->namelen);
    if (!NT_SUCCESS(Status)) {
        ERR("utf16_to_utf8 failed with error %08lx\n", Status);
        ExFreePool(utf8.Buffer);
        return Status;
    }

    name.Length = name.MaximumLength = bmn->namelen;
    name.Buffer = bmn->name;

    // A save that runs now would store the file without its name.
    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    Status = find_file_in_dir(&name, parfcb, &subvol, &inode, &dc, true);
    if (!NT_SUCCESS(Status) && Status != STATUS_OBJECT_NAME_NOT_FOUND) {
        ERR("find_file_in_dir returned %08lx\n", Status);
        goto end;
    }

    if (NT_SUCCESS(Status)) {
        WARN("filename already exists\n");
        Status = STATUS_OBJECT_NAME_COLLISION;
        goto end;
    }

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    fcb = create_fcb(Vcb, PagedPool);
    if (!fcb) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    fcb->Vcb = Vcb;

    fcb->inode_item.generation = Vcb->superblock.generation;
    fcb->inode_item.transid = Vcb->superblock.generation;
    fcb->inode_item.size = 0;
    fcb->inode_item.nbytes = 0;
    fcb->inode_item.block_group = 0;
    fcb->inode_item.nlink = 1;
    fcb->inode_item.uid = UID_NOBODY;
    fcb->inode_item.gid = GID_NOBODY;
    fcb->inode_item.mode = inherit_mode(parfcb, bmn->type == BTRFS_FT_DIR);

    if (bmn->type == BTRFS_FT_BLKDEV || bmn->type == BTRFS_FT_CHRDEV)
        fcb->inode_item.rdev = (minor(bmn->rdev) & 0xFFFFF) | ((major(bmn->rdev) & 0xFFFFFFFFFFF) << 20);
    else
        fcb->inode_item.rdev = 0;

    fcb->inode_item.flags = 0;
    fcb->inode_item.sequence = 1;
    fcb->inode_item.atime = now;
    fcb->inode_item.ctime = now;
    fcb->inode_item.mtime = now;
    fcb->inode_item.otime = now;

    if (bmn->type == BTRFS_FT_DIR)
        fcb->inode_item.mode |= __S_IFDIR;
    else if (bmn->type == BTRFS_FT_CHRDEV)
        fcb->inode_item.mode |= __S_IFCHR;
    else if (bmn->type == BTRFS_FT_BLKDEV)
        fcb->inode_item.mode |= __S_IFBLK;
    else if (bmn->type == BTRFS_FT_FIFO)
        fcb->inode_item.mode |= __S_IFIFO;
    else if (bmn->type == BTRFS_FT_SOCK)
        fcb->inode_item.mode |= __S_IFSOCK;
    else if (bmn->type == BTRFS_FT_SYMLINK)
        fcb->inode_item.mode |= __S_IFLNK;
    else
        fcb->inode_item.mode |= __S_IFREG;

    if (bmn->type != BTRFS_FT_DIR)
        fcb->inode_item.mode &= ~(S_IXUSR | S_IXGRP | S_IXOTH); // remove executable bit if not directory

    // inherit nodatacow flag from parent directory
    if (parfcb->inode_item.flags & BTRFS_INODE_NODATACOW) {
        fcb->inode_item.flags |= BTRFS_INODE_NODATACOW;

        if (bmn->type != BTRFS_FT_DIR)
            fcb->inode_item.flags |= BTRFS_INODE_NODATASUM;
    }

    if (parfcb->inode_item.flags & BTRFS_INODE_COMPRESS)
        fcb->inode_item.flags |= BTRFS_INODE_COMPRESS;

    fcb->prop_compression = parfcb->prop_compression;
    fcb->prop_compression_changed = fcb->prop_compression != PropCompression_None;

    fcb->inode_item_changed = true;

    fcb->Header.IsFastIoPossible = fast_io_possible(fcb);
    fcb->Header.AllocationSize.QuadPart = 0;
    fcb->Header.FileSize.QuadPart = 0;
    fcb->Header.ValidDataLength.QuadPart = 0;

    fcb->atts = 0;

    if (bmn->name[0] == '.')
        fcb->atts |= FILE_ATTRIBUTE_HIDDEN;

    if (bmn->type == BTRFS_FT_DIR)
        fcb->atts |= FILE_ATTRIBUTE_DIRECTORY;

    fcb->atts_changed = false;

    InterlockedIncrement(&parfcb->refcount);
    fcb->subvol = parfcb->subvol;
    fcb->type = bmn->type;

    Status = capture_caller(&subjcont);
    if (!NT_SUCCESS(Status)) {
        reap_fcb(fcb);
        goto end;
    }

    ExAcquireResourceSharedLite(parfileref->fcb->Header.Resource, true);

    Status = SeAssignSecurityEx(parfileref->fcb->sd, NULL, (void**)&fcb->sd, NULL, fcb->type == BTRFS_FT_DIR,
                                SEF_DACL_AUTO_INHERIT | SEF_SACL_AUTO_INHERIT, &subjcont, IoGetFileObjectGenericMapping(), PagedPool);

    ExReleaseResourceLite(parfileref->fcb->Header.Resource);

    if (NT_SUCCESS(Status) && !sd_fits(Vcb, fcb->sd))
        Status = STATUS_INVALID_SECURITY_DESCR;

    if (!NT_SUCCESS(Status)) {
        ERR("SeAssignSecurityEx returned %08lx\n", Status);
        SeReleaseSubjectContext(&subjcont);
        reap_fcb(fcb);
        goto end;
    }

    Status = RtlGetOwnerSecurityDescriptor(fcb->sd, &owner, &defaulted);
    if (!NT_SUCCESS(Status)) {
        WARN("RtlGetOwnerSecurityDescriptor returned %08lx\n", Status);
        fcb->sd_dirty = true;
    } else {
        fcb->inode_item.uid = sid_to_uid(owner);
        fcb->sd_dirty = fcb->inode_item.uid == UID_NOBODY;
    }

    find_gid(fcb, parfcb, &subjcont);

    SeReleaseSubjectContext(&subjcont);

    acquire_fcb_lock_exclusive(Vcb);

    if (bmn->inode == 0) {
        fcb->inode = InterlockedIncrement64(&parfcb->subvol->lastinode);
        fcb->hash = calc_crc32c(0xffffffff, (uint8_t*)&fcb->inode, sizeof(uint64_t));
    } else {
        if (bmn->inode > (uint64_t)parfcb->subvol->lastinode) {
            fcb->inode = parfcb->subvol->lastinode = bmn->inode;
            fcb->hash = calc_crc32c(0xffffffff, (uint8_t*)&fcb->inode, sizeof(uint64_t));
        } else {
            uint32_t hash = calc_crc32c(0xffffffff, (uint8_t*)&bmn->inode, sizeof(uint64_t));

            Status = check_inode_used(Vcb, parfcb->subvol, bmn->inode, hash, Irp);
            if (NT_SUCCESS(Status)) { // STATUS_SUCCESS means inode found
                release_fcb_lock(Vcb);

                WARN("inode collision\n");
                reap_fcb(fcb);
                Status = STATUS_INVALID_PARAMETER;
                goto end;
            } else if (Status != STATUS_NOT_FOUND) {
                ERR("check_inode_used returned %08lx\n", Status);

                release_fcb_lock(Vcb);
                reap_fcb(fcb);
                goto end;
            }

            fcb->inode = bmn->inode;
            fcb->hash = hash;
        }
    }

    if (fcb->type == BTRFS_FT_DIR) {
        fcb->hash_ptrs = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 512, ALLOC_TAG);
        if (!fcb->hash_ptrs) {
            release_fcb_lock(Vcb);

            ERR("out of memory\n");
            reap_fcb(fcb);
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlZeroMemory(fcb->hash_ptrs, sizeof(LIST_ENTRY*) * 512);

        fcb->hash_ptrs_uc = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 256, ALLOC_TAG);
        if (!fcb->hash_ptrs_uc) {
            release_fcb_lock(Vcb);

            ERR("out of memory\n");
            reap_fcb(fcb);
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlZeroMemory(fcb->hash_ptrs_uc, sizeof(LIST_ENTRY*) * 256);
    }

    fileref = create_fileref(Vcb);
    if (!fileref) {
        release_fcb_lock(Vcb);

        ERR("out of memory\n");
        reap_fcb(fcb);
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    fileref->fcb = fcb;

    fcb->created = true;
    fileref->created = true;

    fcb->subvol->root_item.ctransid = Vcb->superblock.generation;
    fcb->subvol->root_item.ctime = now;

    // no rollback machinery, as this is the only thing that can fail
    Status = add_dir_child(parfileref->fcb, fcb->inode, false, &utf8, &name,
                           fcb->type, &dc, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("add_dir_child returned %08lx\n", Status);
        free_fileref(fileref);
        release_fcb_lock(Vcb);
        goto end;
    }

    fileref->parent = parfileref;

    mark_fcb_dirty(fcb);
    mark_fileref_dirty(fileref);

    fileref->dc = dc;
    dc->fileref = fileref;

    ExAcquireResourceExclusiveLite(&parfileref->fcb->nonpaged->dir_children_lock, true);
    InsertTailList(&parfileref->children, &fileref->list_entry);
    ExReleaseResourceLite(&parfileref->fcb->nonpaged->dir_children_lock);

    increase_fileref_refcount(parfileref);

    add_fcb_to_subvol(fcb);
    InsertTailList(&Vcb->all_fcbs, &fcb->list_entry_all);

    if (bmn->type == BTRFS_FT_DIR)
        fileref->fcb->fileref = fileref;

    ExAcquireResourceExclusiveLite(parfcb->Header.Resource, true);
    parfcb->inode_item.size += utf8.Length * 2;
    parfcb->inode_item.transid = Vcb->superblock.generation;
    parfcb->inode_item.sequence++;

    if (!parccb->user_set_change_time)
        parfcb->inode_item.ctime = now;

    if (!parccb->user_set_write_time)
        parfcb->inode_item.mtime = now;

    parfcb->subvol->fcbs_version++;

    ExReleaseResourceLite(parfcb->Header.Resource);
    release_fcb_lock(Vcb);

    parfcb->inode_item_changed = true;
    mark_fcb_dirty(parfcb);

    send_notification_fileref(fileref, bmn->type == BTRFS_FT_DIR ? FILE_NOTIFY_CHANGE_DIR_NAME : FILE_NOTIFY_CHANGE_FILE_NAME, FILE_ACTION_ADDED, NULL);

    if (!parccb->user_set_write_time)
        queue_notification_fcb(parfileref, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_ACTION_MODIFIED, NULL);

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(&Vcb->fileref_lock);
    ExReleaseResourceLite(&Vcb->tree_lock);
    ExFreePool(utf8.Buffer);

    return Status;
}

static void mark_subvol_dirty(device_extension* Vcb, root* r) {
    if (!r->dirty) {
        ExAcquireResourceExclusiveLite(&Vcb->dirty_subvols_lock, true);

        if (!r->dirty) {
            r->dirty = true;
            InsertTailList(&Vcb->dirty_subvols, &r->list_entry_dirty);
        }

        ExReleaseResourceLite(&Vcb->dirty_subvols_lock);
    }

    Vcb->need_write = true;
}

static NTSTATUS recvd_subvol(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, KPROCESSOR_MODE processor_mode) {
    btrfs_received_subvol* brs = (btrfs_received_subvol*)data;
    fcb* fcb;
    NTSTATUS Status;
    LARGE_INTEGER time;
    struct btrfs_timespec now;

    TRACE("(%p, %p, %p, %lu)\n", Vcb, FileObject, data, datalen);

    if (!data || datalen < sizeof(btrfs_received_subvol))
        return STATUS_INVALID_PARAMETER;

    if (!FileObject || !FileObject->FsContext || FileObject->FsContext == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb->subvol)
        return STATUS_INVALID_PARAMETER;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), processor_mode))
        return STATUS_PRIVILEGE_NOT_HELD;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    if (fcb->subvol->root_item.rtransid != 0) {
        WARN("subvol already has received information set\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    RtlCopyMemory(&fcb->subvol->root_item.received_uuid, &brs->uuid, BTRFS_UUID_SIZE);
    fcb->subvol->root_item.stransid = brs->generation;
    fcb->subvol->root_item.rtransid = Vcb->superblock.generation;
    fcb->subvol->root_item.rtime = now;

    fcb->subvol->received = true;
    mark_subvol_dirty(Vcb, fcb->subvol);

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

#define has_prefix(name, len, prefix) ((len) >= sizeof(prefix) - 1 && RtlCompareMemory(name, prefix, sizeof(prefix) - 1) == sizeof(prefix) - 1)

#define is_name(name, len, full) ((len) == sizeof(full) - 1 && RtlCompareMemory(name, full, sizeof(full) - 1) == sizeof(full) - 1)

// Linux shows these to root only, and the notes of transactions are among them.
static bool xattr_hidden(const char* name, USHORT len) {
    return has_prefix(name, len, "trusted.") || has_prefix(name, len, "security.");
}

// What Linux lets a normal user set, besides the names that stand for something of Windows. Root may set any.
static NTSTATUS xattr_allowed(fcb* fcb, ccb* ccb, const char* name, USHORT len, const uint8_t* value, USHORT valuelen,
                              KPROCESSOR_MODE processor_mode) {
    bool owner;

    if (is_name(name, len, EA_DOSATTRIB) || is_name(name, len, EA_EA) || is_name(name, len, EA_CASE_SENSITIVE) ||
        is_name(name, len, EA_PROP_COMPRESSION))
        return STATUS_SUCCESS;

    // Shown as streams, and refused below.
    if (has_prefix(name, len, "user.") && !is_name(name, len, EA_REPARSE))
        return STATUS_SUCCESS;

    if (!is_name(name, len, "system.posix_acl_access") && !is_name(name, len, "system.posix_acl_default"))
        return STATUS_ACCESS_DENIED;

    // A version, then entries of 8 bytes, as Linux checks it.
    if (valuelen < 4 || (valuelen - 4) % 8 || *(uint32_t*)value != 2)
        return STATUS_INVALID_PARAMETER;

    if (ccb->access & WRITE_DAC)
        return STATUS_SUCCESS;

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);
    owner = linux_owner(fcb, processor_mode);
    ExReleaseResourceLite(fcb->Header.Resource);

    return owner ? STATUS_SUCCESS : STATUS_ACCESS_DENIED;
}

static NTSTATUS fsctl_get_xattrs(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, ULONG_PTR* retlen,
                                 KPROCESSOR_MODE processor_mode) {
    LIST_ENTRY* le;
    btrfs_set_xattr* bsxa;
    ULONG reqlen = (ULONG)offsetof(btrfs_set_xattr, data[0]);
    fcb* fcb;
    ccb* ccb;
    bool root;

    if (!data || datalen < reqlen)
        return STATUS_INVALID_PARAMETER;

    if (!FileObject || !FileObject->FsContext || !FileObject->FsContext2 || FileObject->FsContext == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (!(ccb->access & (FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)) && processor_mode == UserMode) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    root = linux_root(processor_mode);

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    le = fcb->xattrs.Flink;
    while (le != &fcb->xattrs) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0 && (root || !xattr_hidden(xa->data, xa->namelen)))
            reqlen += (ULONG)offsetof(btrfs_set_xattr, data[0]) + xa->namelen + xa->valuelen;

        le = le->Flink;
    }

    if (datalen < reqlen) {
        ExReleaseResourceLite(fcb->Header.Resource);
        return STATUS_BUFFER_OVERFLOW;
    }

    bsxa = (btrfs_set_xattr*)data;

    if (reqlen > 0) {
        le = fcb->xattrs.Flink;
        while (le != &fcb->xattrs) {
            xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

            if (xa->valuelen > 0 && (root || !xattr_hidden(xa->data, xa->namelen))) {
                bsxa->namelen = xa->namelen;
                bsxa->valuelen = xa->valuelen;
                memcpy(bsxa->data, xa->data, xa->namelen + xa->valuelen);

                bsxa = (btrfs_set_xattr*)&bsxa->data[xa->namelen + xa->valuelen];
            }

            le = le->Flink;
        }
    }

    bsxa->namelen = 0;
    bsxa->valuelen = 0;
    *retlen = reqlen;

    ExReleaseResourceLite(fcb->Header.Resource);

    return STATUS_SUCCESS;
}

static NTSTATUS fsctl_set_xattr(device_extension* Vcb, PFILE_OBJECT FileObject, void* data, ULONG datalen, PIRP Irp) {
    NTSTATUS Status;
    btrfs_set_xattr* bsxa;
    xattr* xa;
    fcb* fcb;
    ccb* ccb;
    LIST_ENTRY* le;
    bool is_ntacl;
    SECURITY_DESCRIPTOR* folder = NULL;

    static const char stream_pref[] = "user.";
    static const char txf_prefix[] = "trusted.txf.";

    TRACE("(%p, %p, %p, %lu)\n", Vcb, FileObject, data, datalen);

    if (!data || datalen < sizeof(btrfs_set_xattr))
        return STATUS_INVALID_PARAMETER;

    bsxa = (btrfs_set_xattr*)data;

    if (datalen < offsetof(btrfs_set_xattr, data[0]) + bsxa->namelen + bsxa->valuelen)
        return STATUS_INVALID_PARAMETER;

    // As XATTR_NAME_MAX in Linux. btrfs check refuses a longer name.
    if (bsxa->namelen == 0 || bsxa->namelen > 255)
        return STATUS_INVALID_PARAMETER;

    if (!xattr_fits(Vcb, bsxa->namelen, bsxa->valuelen))
        return STATUS_INVALID_PARAMETER;

    if (!FileObject || !FileObject->FsContext || !FileObject->FsContext2 || FileObject->FsContext == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (is_subvol_readonly(fcb->subvol, Irp))
        return STATUS_ACCESS_DENIED;

    if (!(ccb->access & FILE_WRITE_ATTRIBUTES) && Irp->RequestorMode == UserMode) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    // The notes of transactions have these names, and the driver runs what they say.
    if (bsxa->namelen >= sizeof(txf_prefix) - 1 && RtlCompareMemory(bsxa->data, txf_prefix, sizeof(txf_prefix) - 1) == sizeof(txf_prefix) - 1)
        return STATUS_ACCESS_DENIED;

    // Windows trusts these marks, so only the kernel sets them.
    if (bsxa->namelen == sizeof(EA_KERNEL) - 1 && RtlCompareMemory(bsxa->data, EA_KERNEL, sizeof(EA_KERNEL) - 1) == sizeof(EA_KERNEL) - 1)
        return STATUS_ACCESS_DENIED;

    is_ntacl = bsxa->namelen == sizeof(EA_NTACL) - 1 &&
               RtlCompareMemory(bsxa->data, EA_NTACL, sizeof(EA_NTACL) - 1) == sizeof(EA_NTACL) - 1;

    // Linux keeps most names for root, such as security.capability. user.reparse would make a reparse point unchecked.
    if (!is_ntacl && !linux_root(Irp->RequestorMode)) {
        Status = xattr_allowed(fcb, ccb, bsxa->data, bsxa->namelen, (uint8_t*)bsxa->data + bsxa->namelen, bsxa->valuelen,
                               Irp->RequestorMode);
        if (!NT_SUCCESS(Status))
            return Status;
    }

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    if (is_ntacl) {
        ExAcquireResourceSharedLite(&Vcb->fileref_lock, true);
        Status = copy_folder_rules(ccb->fileref, &folder);
        ExReleaseResourceLite(&Vcb->fileref_lock);

        if (!NT_SUCCESS(Status)) {
            ExReleaseResourceLite(&Vcb->tree_lock);
            return Status;
        }
    }

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (is_ntacl) {
        if ((!(ccb->access & WRITE_DAC) || !(ccb->access & WRITE_OWNER)) && Irp->RequestorMode == UserMode) {
            WARN("insufficient privileges\n");
            Status = STATUS_ACCESS_DENIED;
            goto end;
        }

        if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), Irp->RequestorMode)) {
            Status = STATUS_PRIVILEGE_NOT_HELD;
            goto end;
        }

        SECURITY_DESCRIPTOR* old = fcb->sd;

        if (bsxa->valuelen > 0 && RtlValidRelativeSecurityDescriptor(bsxa->data + bsxa->namelen, bsxa->valuelen, 0)) {
            fcb->sd = ExAllocatePoolWithTag(PagedPool, bsxa->valuelen, ALLOC_TAG);
            if (!fcb->sd) {
                ERR("out of memory\n");
                fcb->sd = old;
                Status = STATUS_INSUFFICIENT_RESOURCES;
                goto end;
            }

            RtlCopyMemory(fcb->sd, bsxa->data + bsxa->namelen, bsxa->valuelen);
            fcb->sd_linux = false;
            fcb->sd_deleted = false;
        } else {
            bool was_linux = fcb->sd_linux;

            fcb->sd = NULL;
            Status = fcb_get_sd(fcb, folder, false, Irp);

            if (!NT_SUCCESS(Status)) {
                if (fcb->sd)
                    ExFreePool(fcb->sd);

                fcb->sd = old;
                fcb->sd_linux = was_linux;
                goto end;
            }

            fcb->sd_deleted = true;
        }

        if (old)
            ExFreePool(old);

        fcb->sd_dirty = true;
        linux_rules_changed(fcb);
        mark_fcb_dirty(fcb);

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen == sizeof(EA_DOSATTRIB) - 1 && RtlCompareMemory(bsxa->data, EA_DOSATTRIB, sizeof(EA_DOSATTRIB) - 1) == sizeof(EA_DOSATTRIB) - 1) {
        ULONG atts;

        if (bsxa->valuelen > 0 && get_file_attributes_from_xattr(bsxa->data + bsxa->namelen, bsxa->valuelen, &atts)) {
            // A restore may bring a reparse point back. Anyone else gets it from FSCTL_SET_REPARSE_POINT only.
            if (!linux_root(Irp->RequestorMode))
                atts = (atts & ~FILE_ATTRIBUTE_REPARSE_POINT) | (fcb->atts & FILE_ATTRIBUTE_REPARSE_POINT);

            fcb->atts = atts & ~FILE_ATTRIBUTE_DIRECTORY;

            if (fcb->type == BTRFS_FT_DIR)
                fcb->atts |= FILE_ATTRIBUTE_DIRECTORY;
            else if (fcb->type == BTRFS_FT_SYMLINK)
                fcb->atts |= FILE_ATTRIBUTE_REPARSE_POINT;

            if (fcb->inode == BTRFS_FIRST_FREE_OBJECTID) {
                if (fcb->subvol->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY)
                    fcb->atts |= FILE_ATTRIBUTE_READONLY;
                else
                    fcb->atts &= ~FILE_ATTRIBUTE_READONLY;
            }

            fcb->atts_deleted = false;
        } else {
            bool hidden = ccb->fileref && ccb->fileref->dc && ccb->fileref->dc->utf8.Buffer && ccb->fileref->dc->utf8.Buffer[0] == '.';

            fcb->atts = get_file_attributes(Vcb, fcb->subvol, fcb->inode, fcb->type, hidden, true, Irp);
            fcb->atts_deleted = true;
        }

        fcb->atts_changed = true;
        mark_fcb_dirty(fcb);

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen == sizeof(EA_REPARSE) - 1 && RtlCompareMemory(bsxa->data, EA_REPARSE, sizeof(EA_REPARSE) - 1) == sizeof(EA_REPARSE) - 1) {
        if (fcb->reparse_xattr.Buffer) {
            ExFreePool(fcb->reparse_xattr.Buffer);
            fcb->reparse_xattr.Buffer = NULL;
            fcb->reparse_xattr.Length = fcb->reparse_xattr.MaximumLength = 0;
        }

        if (bsxa->valuelen > 0) {
            fcb->reparse_xattr.Buffer = ExAllocatePoolWithTag(PagedPool, bsxa->valuelen, ALLOC_TAG);
            if (!fcb->reparse_xattr.Buffer) {
                ERR("out of memory\n");
                Status = STATUS_INSUFFICIENT_RESOURCES;
                goto end;
            }

            RtlCopyMemory(fcb->reparse_xattr.Buffer, bsxa->data + bsxa->namelen, bsxa->valuelen);
            fcb->reparse_xattr.Length = fcb->reparse_xattr.MaximumLength = bsxa->valuelen;
        }

        fcb->reparse_xattr_changed = true;
        mark_fcb_dirty(fcb);

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen == sizeof(EA_EA) - 1 && RtlCompareMemory(bsxa->data, EA_EA, sizeof(EA_EA) - 1) == sizeof(EA_EA) - 1) {
        if (!(ccb->access & FILE_WRITE_EA) && Irp->RequestorMode == UserMode) {
            WARN("insufficient privileges\n");
            Status = STATUS_ACCESS_DENIED;
            goto end;
        }

        ANSI_STRING value = { 0 }, joined;

        if (bsxa->valuelen > 0) {
            ULONG offset;

            Status = IoCheckEaBufferValidity((FILE_FULL_EA_INFORMATION*)(bsxa->data + bsxa->namelen), bsxa->valuelen, &offset);

            if (!NT_SUCCESS(Status))
                WARN("IoCheckEaBufferValidity returned %08lx (error at offset %lu)\n", Status, offset);
            else {
                value.Buffer = (char*)bsxa->data + bsxa->namelen;
                value.Length = value.MaximumLength = bsxa->valuelen;
            }
        }

        // The value's own kernel marks go, and the file keeps those it has.
        Status = ea_join(&joined, &value, EA_USER, &fcb->ea_xattr, EA_KEPT | EA_PURGE);
        if (!NT_SUCCESS(Status))
            goto end;

        ea_replace(fcb, &joined);

        fcb->ea_changed = true;
        mark_fcb_dirty(fcb);

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen == sizeof(EA_CASE_SENSITIVE) - 1 && RtlCompareMemory(bsxa->data, EA_CASE_SENSITIVE, sizeof(EA_CASE_SENSITIVE) - 1) == sizeof(EA_CASE_SENSITIVE) - 1) {
        if (bsxa->valuelen > 0 && bsxa->data[bsxa->namelen] == '1') {
            fcb->case_sensitive = true;
            mark_fcb_dirty(fcb);
        }

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen == sizeof(EA_PROP_COMPRESSION) - 1 && RtlCompareMemory(bsxa->data, EA_PROP_COMPRESSION, sizeof(EA_PROP_COMPRESSION) - 1) == sizeof(EA_PROP_COMPRESSION) - 1) {
        static const char lzo[] = "lzo";
        static const char zlib[] = "zlib";
        static const char zstd[] = "zstd";

        if (bsxa->valuelen == sizeof(zstd) - 1 && RtlCompareMemory(bsxa->data + bsxa->namelen, zstd, bsxa->valuelen) == bsxa->valuelen)
            fcb->prop_compression = PropCompression_ZSTD;
        else if (bsxa->valuelen == sizeof(lzo) - 1 && RtlCompareMemory(bsxa->data + bsxa->namelen, lzo, bsxa->valuelen) == bsxa->valuelen)
            fcb->prop_compression = PropCompression_LZO;
        else if (bsxa->valuelen == sizeof(zlib) - 1 && RtlCompareMemory(bsxa->data + bsxa->namelen, zlib, bsxa->valuelen) == bsxa->valuelen)
            fcb->prop_compression = PropCompression_Zlib;
        else
            fcb->prop_compression = PropCompression_None;

        if (fcb->prop_compression != PropCompression_None) {
            fcb->inode_item.flags |= BTRFS_INODE_COMPRESS;
            fcb->inode_item_changed = true;
        }

        fcb->prop_compression_changed = true;
        mark_fcb_dirty(fcb);

        Status = STATUS_SUCCESS;
        goto end;
    } else if (bsxa->namelen >= (sizeof(stream_pref) - 1) && RtlCompareMemory(bsxa->data, stream_pref, sizeof(stream_pref) - 1) == sizeof(stream_pref) - 1) {
        // don't allow xattrs beginning with user., as these appear as streams instead
        Status = STATUS_OBJECT_NAME_INVALID;
        goto end;
    }

    xa = ExAllocatePoolWithTag(PagedPool, offsetof(xattr, data[0]) + bsxa->namelen + bsxa->valuelen, ALLOC_TAG);
    if (!xa) {
        ERR("out of memory\n");
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    le = fcb->xattrs.Flink;
    while (le != &fcb->xattrs) {
        xattr* xa2 = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa2->namelen == bsxa->namelen && RtlCompareMemory(xa2->data, bsxa->data, xa2->namelen) == xa2->namelen) {
            RemoveEntryList(&xa2->list_entry);
            ExFreePool(xa2);
            break;
        }

        le = le->Flink;
    }

    if (le == &fcb->xattrs && !xattr_hash_free(fcb, calc_crc32c(0xfffffffe, (uint8_t*)bsxa->data, bsxa->namelen), NULL, NULL)) {
        ExFreePool(xa);
        Status = STATUS_FILE_SYSTEM_LIMITATION;
        goto end;
    }

    xa->namelen = bsxa->namelen;
    xa->valuelen = bsxa->valuelen;
    xa->dirty = true;
    RtlCopyMemory(xa->data, bsxa->data, bsxa->namelen + bsxa->valuelen);

    InsertTailList(&fcb->xattrs, &xa->list_entry);

    fcb->xattrs_changed = true;
    mark_fcb_dirty(fcb);

    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(fcb->Header.Resource);

    if (folder)
        ExFreePool(folder);

    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static NTSTATUS reserve_subvol(device_extension* Vcb, PFILE_OBJECT FileObject, PIRP Irp) {
    fcb* fcb;
    ccb* ccb;

    TRACE("(%p, %p)\n", Vcb, FileObject);

    // "Reserving" a readonly subvol allows the calling process to write into it until the handle is closed.

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), Irp->RequestorMode))
        return STATUS_PRIVILEGE_NOT_HELD;

    if (!FileObject || !FileObject->FsContext || !FileObject->FsContext2 || FileObject->FsContext == Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (!(fcb->subvol->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY))
        return STATUS_INVALID_PARAMETER;

    if (fcb->subvol->reserved)
        return STATUS_INVALID_PARAMETER;

    fcb->subvol->reserved = PsGetCurrentProcess();
    ccb->reserving = true;

    return STATUS_SUCCESS;
}

static NTSTATUS get_subvol_path(device_extension* Vcb, uint64_t id, WCHAR* out, ULONG outlen, PIRP Irp) {
    LIST_ENTRY* le;
    root* r = NULL;
    NTSTATUS Status;
    file_ref* fr;
    UNICODE_STRING us;

    le = Vcb->roots.Flink;
    while (le != &Vcb->roots) {
        root* r2 = CONTAINING_RECORD(le, root, list_entry);

        if (r2->id == id) {
            r = r2;
            break;
        }

        le = le->Flink;
    }

    if (!r) {
        ERR("couldn't find subvol %I64x\n", id);
        return STATUS_INTERNAL_ERROR;
    }

    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    Status = open_fileref_by_inode(Vcb, r, r->root_item.root_dirid, &fr, Irp);
    if (!NT_SUCCESS(Status)) {
        ExReleaseResourceLite(&Vcb->fileref_lock);
        ERR("open_fileref_by_inode returned %08lx\n", Status);
        return Status;
    }

    us.Buffer = out;
    us.Length = 0;
    us.MaximumLength = (USHORT)min(0xffff, outlen) - sizeof(WCHAR);

    Status = fileref_get_filename(fr, &us, NULL, NULL);

    if (NT_SUCCESS(Status) || Status == STATUS_BUFFER_OVERFLOW) {
        out[us.Length / sizeof(WCHAR)] = 0;
        Irp->IoStatus.Information = us.Length + sizeof(WCHAR);
    } else
        ERR("fileref_get_filename returned %08lx\n", Status);

    free_fileref(fr);

    ExReleaseResourceLite(&Vcb->fileref_lock);

    return Status;
}

static NTSTATUS find_subvol(device_extension* Vcb, void* in, ULONG inlen, void* out, ULONG outlen, PIRP Irp) {
    btrfs_find_subvol* bfs;
    NTSTATUS Status;
    traverse_ptr tp;
    struct btrfs_key searchkey;

    if (!in || inlen < sizeof(btrfs_find_subvol))
        return STATUS_INVALID_PARAMETER;

    if (!out || outlen < sizeof(WCHAR))
        return STATUS_INVALID_PARAMETER;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), Irp->RequestorMode))
        return STATUS_PRIVILEGE_NOT_HELD;

    bfs = (btrfs_find_subvol*)in;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    if (!Vcb->uuid_root) {
        ERR("couldn't find uuid root\n");
        Status = STATUS_NOT_FOUND;
        goto end;
    }

    RtlCopyMemory(&searchkey.objectid, &bfs->uuid[0], sizeof(uint64_t));
    searchkey.type = BTRFS_UUID_KEY_SUBVOL;
    RtlCopyMemory(&searchkey.offset, &bfs->uuid[sizeof(uint64_t)], sizeof(uint64_t));

    Status = find_item(Vcb, Vcb->uuid_root, &tp, &searchkey, false, Irp);

    if (!NT_SUCCESS(Status)) {
        ERR("find_item returned %08lx\n", Status);
        goto end;
    }

    if (!keycmp(searchkey, tp.item->key) && tp.item->size >= sizeof(uint64_t)) {
        uint64_t* id = (uint64_t*)tp.item->data;

        if (bfs->ctransid != 0) {
            struct btrfs_key searchkey2;
            traverse_ptr tp2;

            searchkey2.objectid = *id;
            searchkey2.type = BTRFS_ROOT_ITEM_KEY;
            searchkey2.offset = 0xffffffffffffffff;

            Status = find_item(Vcb, Vcb->root_root, &tp2, &searchkey2, false, Irp);
            if (!NT_SUCCESS(Status)) {
                ERR("find_item returned %08lx\n", Status);
                goto end;
            }

            if (tp2.item->key.objectid == searchkey2.objectid && tp2.item->key.type == searchkey2.type &&
                tp2.item->size >= offsetof(struct btrfs_root_item, otransid)) {
                struct btrfs_root_item* ri = (struct btrfs_root_item*)tp2.item->data;

                if (ri->ctransid == bfs->ctransid) {
                    TRACE("found subvol %I64x\n", *id);
                    Status = get_subvol_path(Vcb, *id, out, outlen, Irp);
                    goto end;
                }
            }
        } else {
            TRACE("found subvol %I64x\n", *id);
            Status = get_subvol_path(Vcb, *id, out, outlen, Irp);
            goto end;
        }
    }

    searchkey.type = BTRFS_UUID_KEY_RECEIVED_SUBVOL;

    Status = find_item(Vcb, Vcb->uuid_root, &tp, &searchkey, false, Irp);

    if (!NT_SUCCESS(Status)) {
        ERR("find_item returned %08lx\n", Status);
        goto end;
    }

    if (!keycmp(searchkey, tp.item->key) && tp.item->size >= sizeof(uint64_t)) {
        uint64_t* ids = (uint64_t*)tp.item->data;
        ULONG i;

        for (i = 0; i < tp.item->size / sizeof(uint64_t); i++) {
            if (bfs->ctransid != 0) {
                struct btrfs_key searchkey2;
                traverse_ptr tp2;

                searchkey2.objectid = ids[i];
                searchkey2.type = BTRFS_ROOT_ITEM_KEY;
                searchkey2.offset = 0xffffffffffffffff;

                Status = find_item(Vcb, Vcb->root_root, &tp2, &searchkey2, false, Irp);
                if (!NT_SUCCESS(Status)) {
                    ERR("find_item returned %08lx\n", Status);
                    goto end;
                }

                if (tp2.item->key.objectid == searchkey2.objectid && tp2.item->key.type == searchkey2.type &&
                    tp2.item->size >= offsetof(struct btrfs_root_item, otransid)) {
                    struct btrfs_root_item* ri = (struct btrfs_root_item*)tp2.item->data;

                    if (ri->ctransid == bfs->ctransid) {
                        TRACE("found subvol %I64x\n", ids[i]);
                        Status = get_subvol_path(Vcb, ids[i], out, outlen, Irp);
                        goto end;
                    }
                }
            } else {
                TRACE("found subvol %I64x\n", ids[i]);
                Status = get_subvol_path(Vcb, ids[i], out, outlen, Irp);
                goto end;
            }
        }
    }

    Status = STATUS_NOT_FOUND;

end:
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

static bool page_file_after(device_extension* Vcb, device* dev, uint64_t size) {
    bool found = false;

    ExAcquireResourceSharedLite(&Vcb->chunk_lock, true);

    for (LIST_ENTRY* le = Vcb->chunks.Flink; le != &Vcb->chunks && !found; le = le->Flink) {
        chunk* c = CONTAINING_RECORD(le, chunk, list_entry);

        for (uint16_t i = 0; c->page_file && i < c->chunk_item->num_stripes; i++) {
            if (c->devices[i] == dev && c->chunk_item->stripe[i].offset + c->chunk_item->length > size)
                found = true;
        }
    }

    ExReleaseResourceLite(&Vcb->chunk_lock);

    return found;
}

static NTSTATUS resize_device(device_extension* Vcb, void* data, ULONG len, PIRP Irp) {
    btrfs_resize* br = (btrfs_resize*)data;
    NTSTATUS Status;
    LIST_ENTRY* le;
    device* dev = NULL;

    TRACE("(%p, %p, %lu)\n", Vcb, data, len);

    if (!data || len < sizeof(btrfs_resize) || (br->size & (Vcb->superblock.sectorsize - 1)) != 0)
        return STATUS_INVALID_PARAMETER;

    if (!SeSinglePrivilegeCheck(RtlConvertLongToLuid(SE_MANAGE_VOLUME_PRIVILEGE), Irp->RequestorMode))
        return STATUS_PRIVILEGE_NOT_HELD;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    ExAcquireResourceExclusiveLite(&Vcb->tree_lock, true);

    le = Vcb->devices.Flink;
    while (le != &Vcb->devices) {
        device* dev2 = CONTAINING_RECORD(le, device, list_entry);

        if (dev2->devitem.devid == br->device) {
            dev = dev2;
            break;
        }

        le = le->Flink;
    }

    if (!dev) {
        ERR("could not find device %I64x\n", br->device);
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (!dev->devobj) {
        ERR("trying to resize missing device\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (dev->readonly) {
        ERR("trying to resize readonly device\n");
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    if (br->size > 0 && dev->devitem.total_bytes == br->size) {
        TRACE("size unchanged, returning STATUS_SUCCESS\n");
        Status = STATUS_SUCCESS;
        goto end;
    }

    if (br->size > 0 && dev->devitem.total_bytes > br->size) { // shrink device
        bool need_balance = true;
        uint64_t old_size, delta;

        le = dev->space.Flink;
        while (le != &dev->space) {
            space* s = CONTAINING_RECORD(le, space, list_entry);

            if (s->address <= br->size && s->address + s->size >= dev->devitem.total_bytes) {
                need_balance = false;
                break;
            }

            le = le->Flink;
        }

        delta = dev->devitem.total_bytes - br->size;

        if (need_balance) {
            OBJECT_ATTRIBUTES oa;
            int i;

            if (Vcb->balance.thread) {
                WARN("balance already running\n");
                Status = STATUS_DEVICE_NOT_READY;
                goto end;
            }

            if (page_file_after(Vcb, dev, br->size)) {
                WARN("cannot shrink, a page file or the hibernation file is in the way\n");
                Status = STATUS_DEVICE_NOT_READY;
                goto end;
            }

            RtlZeroMemory(Vcb->balance.opts, sizeof(btrfs_balance_opts) * 3);

            for (i = 0; i < 3; i++) {
                Vcb->balance.opts[i].flags = BTRFS_BALANCE_OPTS_ENABLED | BTRFS_BALANCE_OPTS_DEVID | BTRFS_BALANCE_OPTS_DRANGE;
                Vcb->balance.opts[i].devid = dev->devitem.devid;
                Vcb->balance.opts[i].drange_start = br->size;
                Vcb->balance.opts[i].drange_end = dev->devitem.total_bytes;
            }

            Vcb->balance.paused = false;
            Vcb->balance.shrinking = true;
            Vcb->balance.stopping = false;
            Vcb->balance.status = STATUS_SUCCESS;
            KeInitializeEvent(&Vcb->balance.event, NotificationEvent, !Vcb->balance.paused);
            KeInitializeEvent(&Vcb->balance.finished, NotificationEvent, false);

            Status = space_list_subtract2(&dev->space, NULL, br->size, delta,
                                          NULL, NULL);
            if (!NT_SUCCESS(Status))
                goto end;

            InitializeObjectAttributes(&oa, NULL, OBJ_KERNEL_HANDLE, NULL, NULL);

            Status = PsCreateSystemThread(&Vcb->balance.thread, 0, &oa, NULL, NULL, balance_thread, Vcb);
            if (!NT_SUCCESS(Status)) {
                ERR("PsCreateSystemThread returned %08lx\n", Status);
                goto end;
            }

            Status = STATUS_MORE_PROCESSING_REQUIRED;

            goto end;
        }

        old_size = dev->devitem.total_bytes;
        dev->devitem.total_bytes = br->size;

        Status = update_dev_item(Vcb, dev, Irp);
        if (!NT_SUCCESS(Status)) {
            ERR("update_dev_item returned %08lx\n", Status);
            dev->devitem.total_bytes = old_size;
            goto end;
        }

        Status = space_list_subtract2(&dev->space, NULL, br->size, delta,
                                      NULL, NULL);
        if (!NT_SUCCESS(Status)) {
            dev->devitem.total_bytes = old_size;
            goto end;
        }

        Vcb->superblock.total_bytes -= delta;
    } else { // extend device
        GET_LENGTH_INFORMATION gli;
        uint64_t old_size, delta;

        Status = dev_ioctl(dev->devobj, IOCTL_DISK_GET_LENGTH_INFO, NULL, 0,
                           &gli, sizeof(gli), true, NULL);
        if (!NT_SUCCESS(Status)) {
            ERR("IOCTL_DISK_GET_LENGTH_INFO returned %08lx\n", Status);
            goto end;
        }

        if (br->size == 0) {
            br->size = gli.Length.QuadPart;

            if (dev->devitem.total_bytes == br->size) {
                TRACE("size unchanged, returning STATUS_SUCCESS\n");
                Status = STATUS_SUCCESS;
                goto end;
            }

            if (br->size == 0) {
                ERR("IOCTL_DISK_GET_LENGTH_INFO returned 0 length\n");
                Status = STATUS_INTERNAL_ERROR;
                goto end;
            }
        } else if ((uint64_t)gli.Length.QuadPart < br->size) {
            ERR("device was %I64x bytes, trying to extend to %I64x\n", gli.Length.QuadPart, br->size);
            Status = STATUS_INVALID_PARAMETER;
            goto end;
        }

        delta = br->size - dev->devitem.total_bytes;

        old_size = dev->devitem.total_bytes;
        dev->devitem.total_bytes = br->size;

        Status = update_dev_item(Vcb, dev, Irp);
        if (!NT_SUCCESS(Status)) {
            ERR("update_dev_item returned %08lx\n", Status);
            dev->devitem.total_bytes = old_size;
            goto end;
        }

        // The new space starts where the device used to end.
        Status = space_list_add2(&dev->space, NULL, old_size,
                                 delta, NULL, NULL);
        if (!NT_SUCCESS(Status)) {
            dev->devitem.total_bytes = old_size;
            goto end;
        }

        Vcb->superblock.total_bytes += delta;
    }

    Status = STATUS_SUCCESS;
    Vcb->need_write = true;

end:
    ExReleaseResourceLite(&Vcb->tree_lock);

    if (NT_SUCCESS(Status))
        FsRtlNotifyVolumeEvent(Vcb->root_file, FSRTL_VOLUME_CHANGE_SIZE);

    return Status;
}

static NTSTATUS fsctl_oplock(device_extension* Vcb, PIRP* Pirp) {
    NTSTATUS Status;
    PIRP Irp = *Pirp;
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    uint32_t fsctl = IrpSp->Parameters.FileSystemControl.FsControlCode;
    PFILE_OBJECT FileObject = IrpSp->FileObject;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;
    file_ref* fileref = ccb ? ccb->fileref : NULL;
    PREQUEST_OPLOCK_INPUT_BUFFER buf = NULL;
    bool oplock_request = false, oplock_ack = false;
    ULONG oplock_count = 0;

    if (!fcb) {
        ERR("fcb was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (!fileref) {
        ERR("fileref was NULL\n");
        return STATUS_INVALID_PARAMETER;
    }

    if (fcb->type != BTRFS_FT_REG_FILE && fcb->type != BTRFS_FT_DIR)
        return STATUS_INVALID_PARAMETER;

    if (fsctl == FSCTL_REQUEST_OPLOCK) {
        if (IrpSp->Parameters.FileSystemControl.InputBufferLength < sizeof(REQUEST_OPLOCK_INPUT_BUFFER))
            return STATUS_BUFFER_TOO_SMALL;

        if (IrpSp->Parameters.FileSystemControl.OutputBufferLength < sizeof(REQUEST_OPLOCK_OUTPUT_BUFFER))
            return STATUS_BUFFER_TOO_SMALL;

        buf = Irp->AssociatedIrp.SystemBuffer;

        // flags are mutually exclusive
        if (buf->Flags & REQUEST_OPLOCK_INPUT_FLAG_REQUEST && buf->Flags & REQUEST_OPLOCK_INPUT_FLAG_ACK)
            return STATUS_INVALID_PARAMETER;

        oplock_request = buf->Flags & REQUEST_OPLOCK_INPUT_FLAG_REQUEST;
        oplock_ack = buf->Flags & REQUEST_OPLOCK_INPUT_FLAG_ACK;

        if (!oplock_request && !oplock_ack)
            return STATUS_INVALID_PARAMETER;
    }

    bool shared_request = (fsctl == FSCTL_REQUEST_OPLOCK_LEVEL_2) || (fsctl == FSCTL_REQUEST_OPLOCK && !(buf->RequestedOplockLevel & OPLOCK_LEVEL_CACHE_WRITE));

    if (fcb->type == BTRFS_FT_DIR && (fsctl != FSCTL_REQUEST_OPLOCK || !shared_request)) {
        WARN("oplock requests on directories can only be for read or read-handle oplocks\n");
        return STATUS_INVALID_PARAMETER;
    }

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fsctl == FSCTL_REQUEST_OPLOCK_LEVEL_1 || fsctl == FSCTL_REQUEST_BATCH_OPLOCK || fsctl == FSCTL_REQUEST_FILTER_OPLOCK ||
        fsctl == FSCTL_REQUEST_OPLOCK_LEVEL_2 || oplock_request) {
        if (shared_request) {
            if (fcb->type == BTRFS_FT_REG_FILE) {
                if (fFsRtlCheckLockForOplockRequest)
                    oplock_count = !fFsRtlCheckLockForOplockRequest(&fcb->lock, &fcb->Header.AllocationSize);
                else if (fFsRtlAreThereCurrentOrInProgressFileLocks)
                    oplock_count = fFsRtlAreThereCurrentOrInProgressFileLocks(&fcb->lock);
                else
                    oplock_count = FsRtlAreThereCurrentFileLocks(&fcb->lock);
            }
        } else
            oplock_count = fileref->open_count;
    }

    if ((fsctl == FSCTL_REQUEST_FILTER_OPLOCK || fsctl == FSCTL_REQUEST_BATCH_OPLOCK ||
        (fsctl == FSCTL_REQUEST_OPLOCK && buf->RequestedOplockLevel & OPLOCK_LEVEL_CACHE_HANDLE)) &&
        fileref->delete_on_close) {
        ExReleaseResourceLite(fcb->Header.Resource);
        ExReleaseResourceLite(&Vcb->tree_lock);
        return STATUS_DELETE_PENDING;
    }

    Status = FsRtlOplockFsctrl(fcb_oplock(fcb), Irp, oplock_count);

    *Pirp = NULL;

    fcb->Header.IsFastIoPossible = fast_io_possible(fcb);

    ExReleaseResourceLite(fcb->Header.Resource);
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

#ifdef CRASH_ON_SHARED // for tests/crash-dump/test.sh
static void __stdcall crash_now(PKDPC dpc, PVOID con, PVOID arg1, PVOID arg2) {
    UNUSED(dpc);
    UNUSED(con);
    UNUSED(arg1);
    UNUSED(arg2);
    KeBugCheckEx(0xE2, 0, 0, 0, 0);
}

// A second later, Windows has the answer and is ready to write a dump.
static void crash_soon(void) {
    static KTIMER timer;
    static KDPC dpc;
    LARGE_INTEGER second = { .QuadPart = -10000000 };

    KeInitializeTimer(&timer);
    KeInitializeDpc(&dpc, crash_now, NULL);
    KeSetTimer(&timer, second, &dpc);
}
#endif

// Tells the kernel where the hibernation file or the page file is on the disk. The kernel then writes the image or a
// crash dump there itself, without the driver. So the answer is in bytes from the start of the partition, and the file
// is refused unless every byte of it has one fixed place.
static NTSTATUS query_retrieval_pointers(device_extension* Vcb, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    PFILE_OBJECT FileObject = IrpSp->FileObject;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;
    file_ref* fileref = ccb ? ccb->fileref : NULL;
    LARGE_INTEGER* pairs;
    LARGE_INTEGER** out = Irp->UserBuffer;
    uint64_t size, pos = 0;
    ULONG num = 0, max_pairs = 1;
    LIST_ENTRY* le;
    NTSTATUS Status;
    UNICODE_STRING hiberfil, pagefile;
    bool for_dump;

    if (Irp->RequestorMode != KernelMode || !fcb || !fileref || !(fcb->Header.Flags2 & FSRTL_FLAG2_IS_PAGING_FILE))
        return STATUS_INVALID_PARAMETER;

    if (IrpSp->Parameters.FileSystemControl.InputBufferLength != sizeof(LARGE_INTEGER) ||
        IrpSp->Parameters.FileSystemControl.OutputBufferLength != sizeof(LARGE_INTEGER*) || !out)
        return STATUS_INVALID_PARAMETER;

    RtlInitUnicodeString(&hiberfil, L"hiberfil.sys");
    RtlInitUnicodeString(&pagefile, L"pagefile.sys");

    if (fileref->parent != Vcb->root_fileref || !fileref->dc)
        return STATUS_NOT_SUPPORTED;

    for_dump = RtlEqualUnicodeString(&fileref->dc->name, &pagefile, true);

    if (for_dump ? !may_write_dumps(Vcb) : !RtlEqualUnicodeString(&fileref->dc->name, &hiberfil, true))
        return STATUS_NOT_SUPPORTED;

    size = ((LARGE_INTEGER*)IrpSp->Parameters.FileSystemControl.Type3InputBuffer)->QuadPart;

    if (Vcb->readonly)
        return STATUS_MEDIA_WRITE_PROTECTED;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (size == 0 || size > fcb->inode_item.size) {
        Status = STATUS_INVALID_PARAMETER;
        goto end;
    }

    // A balance moves blocks, and with several devices one offset does not name one place.
    if (Vcb->balance.thread || Vcb->superblock.num_devices != 1) {
        Status = STATUS_NOT_SUPPORTED;
        goto end;
    }

    if ((fcb->inode_item.flags & (BTRFS_INODE_NODATACOW | BTRFS_INODE_NODATASUM)) != (BTRFS_INODE_NODATACOW | BTRFS_INODE_NODATASUM)) {
        Status = STATUS_NOT_SUPPORTED;
        goto end;
    }

    le = fcb->extents.Flink;
    while (le != &fcb->extents) {
        max_pairs++;
        le = le->Flink;
    }

    pairs = ExAllocatePoolWithTag(NonPagedPool, max_pairs * 2 * sizeof(LARGE_INTEGER), ALLOC_TAG);
    if (!pairs) {
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    le = fcb->extents.Flink;
    while (le != &fcb->extents && pos < size) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);
        struct btrfs_file_extent_item* ed = &ext->extent_data;
        uint64_t addr, phys;
        chunk* c;

        le = le->Flink;

        if (ext->ignore)
            continue;

        // A dump leaves the blocks of others alone, such as those of a snapshot.
        if (for_dump && !ext->unique) {
#ifdef CRASH_ON_SHARED
            crash_soon();
#endif
            break;
        }

        // A hole, or data that is inline, compressed or not yet written. A snapshot may share the blocks of the
        // hibernation file: its copy of this file is worth nothing.
        if (ext->offset != pos || ed->type != BTRFS_FILE_EXTENT_REG || ed->compression != BTRFS_COMPRESS_NONE ||
            ed->encryption != 0 || ed->other_encoding != 0 || ed->disk_bytenr == 0 || ed->num_bytes == 0)
            break;

        addr = ed->disk_bytenr + ed->offset;
        c = get_chunk_from_address(Vcb, addr);

        // Only a plain data chunk keeps one copy, at one place.
        if (!c || c->chunk_item->type != BTRFS_BLOCK_GROUP_DATA || c->chunk_item->num_stripes != 1 || c->readonly || c->reloc ||
            addr + ed->num_bytes > c->offset + c->chunk_item->length)
            break;

        phys = c->chunk_item->stripe[0].offset + addr - c->offset;

        if (num > 0 && (uint64_t)(pairs[(num - 1) * 2 + 1].QuadPart + pairs[(num - 1) * 2].QuadPart) == phys)
            pairs[(num - 1) * 2].QuadPart += ed->num_bytes;
        else {
            pairs[num * 2].QuadPart = ed->num_bytes;
            pairs[num * 2 + 1].QuadPart = phys;
            num++;
        }

        pos += ed->num_bytes;
    }

    if (pos < size) {
        ExFreePool(pairs);
        Status = STATUS_NOT_SUPPORTED;
        goto end;
    }

    pairs[(num - 1) * 2].QuadPart -= pos - size;
    pairs[num * 2].QuadPart = 0;
    pairs[num * 2 + 1].QuadPart = 0;

    *out = pairs;
    Status = STATUS_SUCCESS;

end:
    ExReleaseResourceLite(fcb->Header.Resource);
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

// METHOD_NEITHER: user_in and user_out are the caller's own pointers.
static NTSTATUS get_retrieval_pointers(device_extension* Vcb, PFILE_OBJECT FileObject, PIRP Irp, void* user_in,
                                       ULONG inlen, void* user_out, ULONG outlen, ULONG_PTR* retlen) {
    NTSTATUS Status;
    fcb* fcb;
    STARTING_VCN_INPUT_BUFFER vcn, *in = &vcn;
    RETRIEVAL_POINTERS_BUFFER* out;
    ULONG count = 0;

    TRACE("get_retrieval_pointers(%p, %p, %p, %lx, %p, %lx, %p)\n", Vcb, FileObject, user_in, inlen,
                                                                    user_out, outlen, retlen);

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;

    if (!fcb)
        return STATUS_INVALID_PARAMETER;

    if (inlen < sizeof(STARTING_VCN_INPUT_BUFFER) || !user_in || !user_out)
        return STATUS_INVALID_PARAMETER;

    try {
        if (Irp->RequestorMode != KernelMode)
            ProbeForRead(user_in, sizeof(vcn), 1);

        copy_guarded(&vcn, user_in, sizeof(vcn));
    } except (EXCEPTION_EXECUTE_HANDLER) {
        return GetExceptionCode();
    }

    if (in->StartingVcn.QuadPart < 0)
        return STATUS_INVALID_PARAMETER;

    if (outlen < offsetof(RETRIEVAL_POINTERS_BUFFER, Extents[0]))
        return STATUS_BUFFER_TOO_SMALL;

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    // Each extent can come after a hole, and the file can end with one.
    for (LIST_ENTRY* le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        count++;
    }

    outlen = (ULONG)min(outlen, offsetof(RETRIEVAL_POINTERS_BUFFER, Extents[0]) + ((2 * (uint64_t)count) + 1) * sizeof(out->Extents[0]));

    out = ExAllocatePoolWithTag(PagedPool, outlen, ALLOC_TAG);
    if (!out) {
        ExReleaseResourceLite(fcb->Header.Resource);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    RtlZeroMemory(out, outlen); // the padding after ExtentCount goes to the caller too

    *retlen = 0;

    try {
        LIST_ENTRY* le = fcb->extents.Flink;
        extent* first_ext = NULL;
        unsigned int num_extents = 0, first_extent_num = 0, i;
        uint64_t num_sectors, last_off = 0;

        num_sectors = (fcb->inode_item.size + Vcb->superblock.sectorsize - 1) >> Vcb->sector_shift;

        while (le != &fcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (ext->ignore || ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
                le = le->Flink;
                continue;
            }

            if (ext->offset > last_off)
                num_extents++;

            if ((ext->offset >> Vcb->sector_shift) <= (uint64_t)in->StartingVcn.QuadPart &&
                (ext->offset + ext->extent_data.ram_bytes) >> Vcb->sector_shift > (uint64_t)in->StartingVcn.QuadPart) {
                first_ext = ext;
                first_extent_num = num_extents;
            }

            num_extents++;

            last_off = ext->offset + ext->extent_data.ram_bytes;

            le = le->Flink;
        }

        if (num_sectors > last_off >> Vcb->sector_shift)
            num_extents++;

        if (!first_ext) {
            Status = STATUS_END_OF_FILE;
            leave;
        }

        out->ExtentCount = num_extents - first_extent_num;
        out->StartingVcn.QuadPart = first_ext->offset >> Vcb->sector_shift;
        outlen -= offsetof(RETRIEVAL_POINTERS_BUFFER, Extents[0]);
        *retlen = offsetof(RETRIEVAL_POINTERS_BUFFER, Extents[0]);

        le = &first_ext->list_entry;
        i = 0;
        last_off = first_ext->offset;

        while (le != &fcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (ext->ignore || ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
                le = le->Flink;
                continue;
            }

            if (ext->offset > last_off) {
                if (outlen < sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER)) {
                    Status = STATUS_BUFFER_OVERFLOW;
                    leave;
                }

                out->Extents[i].NextVcn.QuadPart = ext->offset >> Vcb->sector_shift;
                out->Extents[i].Lcn.QuadPart = -1;

                outlen -= sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
                *retlen += sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
                i++;
            }

            if (outlen < sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER)) {
                Status = STATUS_BUFFER_OVERFLOW;
                leave;
            }

            out->Extents[i].NextVcn.QuadPart = (ext->offset + ext->extent_data.ram_bytes) >> Vcb->sector_shift;

            if (ext->extent_data.compression == BTRFS_COMPRESS_NONE)
                out->Extents[i].Lcn.QuadPart = (ext->extent_data.disk_bytenr + ext->extent_data.offset) >> Vcb->sector_shift;
            else
                out->Extents[i].Lcn.QuadPart = -1;

            outlen -= sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
            *retlen += sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
            i++;

            last_off = ext->offset + ext->extent_data.ram_bytes;

            le = le->Flink;
        }

        if (num_sectors << Vcb->sector_shift > last_off) {
            if (outlen < sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER)) {
                Status = STATUS_BUFFER_OVERFLOW;
                leave;
            }

            out->Extents[i].NextVcn.QuadPart = num_sectors;
            out->Extents[i].Lcn.QuadPart = -1;

            outlen -= sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
            *retlen += sizeof(LARGE_INTEGER) + sizeof(LARGE_INTEGER);
        }

        Status = STATUS_SUCCESS;
    } finally {
        ExReleaseResourceLite(fcb->Header.Resource);
    }

    if (NT_SUCCESS(Status) || Status == STATUS_BUFFER_OVERFLOW) {
        NTSTATUS Status2 = return_buffer(Irp, user_out, out, (ULONG)*retlen, true);

        if (!NT_SUCCESS(Status2)) {
            Status = Status2;
            *retlen = 0;
        }
    } else
        *retlen = 0;

    ExFreePool(out);

    return Status;
}

static NTSTATUS add_csum_sparse_extents(device_extension* Vcb, uint64_t sparse_extents, uint8_t** ptr, bool found, void* hash_ptr) {
    if (!found) {
        uint8_t* sector = ExAllocatePoolWithTag(PagedPool, Vcb->superblock.sectorsize, ALLOC_TAG);

        if (!sector) {
            ERR("out of memory\n");
            return STATUS_INSUFFICIENT_RESOURCES;
        }

        memset(sector, 0, Vcb->superblock.sectorsize);

        get_sector_csum(Vcb, sector, hash_ptr);

        ExFreePool(sector);
    }

    switch (Vcb->superblock.csum_type) {
        case BTRFS_CSUM_TYPE_CRC32: {
            uint32_t* csum = (uint32_t*)*ptr;
            uint32_t sparse_hash = *(uint32_t*)hash_ptr;

            for (uint64_t i = 0; i < sparse_extents; i++) {
                csum[i] = sparse_hash;
            }

            break;
        }

        case BTRFS_CSUM_TYPE_XXHASH: {
            uint64_t* csum = (uint64_t*)*ptr;
            uint64_t sparse_hash = *(uint64_t*)hash_ptr;

            for (uint64_t i = 0; i < sparse_extents; i++) {
                csum[i] = sparse_hash;
            }

            break;
        }

        case BTRFS_CSUM_TYPE_SHA256:
        case BTRFS_CSUM_TYPE_BLAKE2: {
            uint8_t* csum = (uint8_t*)*ptr;

            for (uint64_t i = 0; i < sparse_extents; i++) {
                memcpy(csum, hash_ptr, 32);
                csum += 32;
            }

            break;
        }

        default:
            ERR("unrecognized hash type %x\n", Vcb->superblock.csum_type);
            return STATUS_INTERNAL_ERROR;
    }

    *ptr += sparse_extents * Vcb->csum_size;

    return STATUS_SUCCESS;
}

static NTSTATUS get_csum_info(device_extension* Vcb, PFILE_OBJECT FileObject, btrfs_csum_info* buf, ULONG buflen,
                              ULONG_PTR* retlen, KPROCESSOR_MODE processor_mode) {
    NTSTATUS Status;
    fcb* fcb;
    ccb* ccb;

    TRACE("get_csum_info(%p, %p, %p, %lx, %p, %x)\n", Vcb, FileObject, buf, buflen, retlen, processor_mode);

    if (!FileObject)
        return STATUS_INVALID_PARAMETER;

    fcb = FileObject->FsContext;
    ccb = FileObject->FsContext2;

    if (!fcb || !ccb)
        return STATUS_INVALID_PARAMETER;

    if (!buf)
        return STATUS_INVALID_PARAMETER;

    if (buflen < offsetof(btrfs_csum_info, data[0]))
        return STATUS_BUFFER_TOO_SMALL;


    if (processor_mode == UserMode && !(ccb->access & (FILE_READ_DATA | FILE_WRITE_DATA))) {
        WARN("insufficient privileges\n");
        return STATUS_ACCESS_DENIED;
    }

    ExAcquireResourceSharedLite(fcb->Header.Resource, true);

    try {
        LIST_ENTRY* le;
        uint8_t* ptr;
        uint64_t last_off;
        uint8_t sparse_hash[MAX_HASH_SIZE];
        bool sparse_hash_found = false;

        if (fcb->ads) {
            Status = STATUS_INVALID_DEVICE_REQUEST;
            leave;
        }

        if (fcb->type == BTRFS_FT_DIR) {
            Status = STATUS_FILE_IS_A_DIRECTORY;
            leave;
        }

        if (fcb->inode_item.flags & BTRFS_INODE_NODATASUM) {
            Status = STATUS_INVALID_DEVICE_REQUEST;
            leave;
        }

        buf->csum_type = Vcb->superblock.csum_type;
        buf->csum_length = Vcb->csum_size;

        le = fcb->extents.Flink;
        while (le != &fcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);

            if (ext->ignore) {
                le = le->Flink;
                continue;
            }

            if (ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
                buf->num_sectors = 0;
                *retlen = offsetof(btrfs_csum_info, data[0]);
                Status = STATUS_SUCCESS;
                leave;
            }

            le = le->Flink;
        }

        buf->num_sectors = (fcb->inode_item.size + Vcb->superblock.sectorsize - 1) >> Vcb->sector_shift;

        if (buf->num_sectors > (buflen - offsetof(btrfs_csum_info, data[0])) / buf->csum_length) {
            Status = STATUS_BUFFER_OVERFLOW;
            *retlen = offsetof(btrfs_csum_info, data[0]);
            leave;
        }

        ptr = buf->data;
        last_off = 0; // in sectors

        // A file may hold reserved extents past its end. Only its own sectors fit in the answer.
        le = fcb->extents.Flink;
        while (le != &fcb->extents) {
            extent* ext = CONTAINING_RECORD(le, extent, list_entry);
            uint64_t start, end, skip;

            if (ext->ignore || ext->extent_data.type == BTRFS_FILE_EXTENT_INLINE) {
                le = le->Flink;
                continue;
            }

            start = ext->offset >> Vcb->sector_shift;
            end = start + (ext->extent_data.num_bytes >> Vcb->sector_shift);

            if (end > buf->num_sectors)
                end = buf->num_sectors;

            if (start >= end || end <= last_off) {
                le = le->Flink;
                continue;
            }

            if (start > last_off) {
                add_csum_sparse_extents(Vcb, start - last_off, &ptr, sparse_hash_found, sparse_hash);
                sparse_hash_found = true;
                last_off = start;
            }

            skip = last_off - start;

            if (ext->extent_data.compression == BTRFS_COMPRESS_NONE && ext->csum)
                memcpy(ptr, (uint8_t*)ext->csum + (skip * Vcb->csum_size), (end - last_off) * Vcb->csum_size);
            else
                memset(ptr, 0, (end - last_off) * Vcb->csum_size); // dummy value for compressed extents

            ptr += (end - last_off) * Vcb->csum_size;
            last_off = end;

            le = le->Flink;
        }

        if (buf->num_sectors > last_off)
            add_csum_sparse_extents(Vcb, buf->num_sectors - last_off, &ptr, sparse_hash_found, sparse_hash);

        *retlen = offsetof(btrfs_csum_info, data[0]) + (buf->csum_length * buf->num_sectors);
        Status = STATUS_SUCCESS;
    } finally {
        ExReleaseResourceLite(fcb->Header.Resource);
    }

    return Status;
}

#ifndef FSCTL_CHECK_FOR_SECTION
#define FSCTL_CHECK_FOR_SECTION CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 210, METHOD_BUFFERED, FILE_ANY_ACCESS)
#endif

// Undocumented. Windows servicing asks this before it replaces a file: is the file running as a program?
static NTSTATUS check_for_section(PFILE_OBJECT FileObject) {
    NTSTATUS Status = STATUS_SUCCESS;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;

    if (!fcb || !ccb || fcb == fcb->Vcb->volume_fcb || fcb->type != BTRFS_FT_REG_FILE)
        return STATUS_INVALID_PARAMETER;

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb->deleted || (ccb->fileref && ccb->fileref->deleted))
        Status = STATUS_FILE_DELETED;
    else if (!MmFlushImageSection(&fcb->nonpaged->segment_object, MmFlushForDelete))
        Status = STATUS_SHARING_VIOLATION;

    ExReleaseResourceLite(fcb->Header.Resource);

    return Status;
}

// Windows servicing reads the size of NTFS's transaction log, to make sure that a transaction fits.
// We have no such log, so describe a big empty one.
static NTSTATUS query_txf_log(TXFS_QUERY_RM_INFORMATION* info, ULONG length, ULONG_PTR* retlen) {
    static const ULONG containers = 1024, container_size = 10 * 1024 * 1024;

    if (!info || length < sizeof(TXFS_QUERY_RM_INFORMATION))
        return STATUS_BUFFER_TOO_SMALL;

    RtlZeroMemory(info, sizeof(TXFS_QUERY_RM_INFORMATION));
    info->BytesRequired = sizeof(TXFS_QUERY_RM_INFORMATION);
    info->LogContainerSize = container_size;
    info->LogContainerCount = info->LogContainerCountMax = containers;
    info->LogContainerCountMin = 2;
    info->LogGrowthIncrement = 1;
    info->Flags = TXFS_RM_FLAG_LOG_GROWTH_INCREMENT_NUM_CONTAINERS;
    info->LoggingMode = TXFS_LOGGING_MODE_SIMPLE;
    info->RmState = TXFS_RM_STATE_ACTIVE;
    info->LogCapacity = info->LogFree = (ULONGLONG)containers * container_size;

    *retlen = sizeof(TXFS_QUERY_RM_INFORMATION);

    return STATUS_SUCCESS;
}

// As NTFS: a lock or a dismount is asked on a handle of the volume, opened for writing or with SeManageVolumePrivilege.
static NTSTATUS may_manage_volume(PIRP Irp) {
    PFILE_OBJECT FileObject = IoGetCurrentIrpStackLocation(Irp)->FileObject;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;

    if (Irp->RequestorMode == KernelMode)
        return STATUS_SUCCESS;

    if (!fcb || !ccb || fcb != fcb->Vcb->volume_fcb)
        return STATUS_INVALID_PARAMETER;

    if (!ccb->manage_volume_privilege && !(ccb->access & (FILE_WRITE_DATA | FILE_APPEND_DATA)))
        return STATUS_ACCESS_DENIED;

    return STATUS_SUCCESS;
}

// The requests that are about one file. A handle on the volume itself (\\.\C:) has no file, no subvolume and no name.
static bool needs_file(uint32_t type) {
    switch (type) {
        case FSCTL_GET_RETRIEVAL_POINTERS:
        case FSCTL_GET_OBJECT_ID:
        case FSCTL_CREATE_OR_GET_OBJECT_ID:
        case FSCTL_SET_REPARSE_POINT:
        case FSCTL_DELETE_REPARSE_POINT:
        case FSCTL_SET_SPARSE:
        case FSCTL_SET_ZERO_DATA:
        case FSCTL_QUERY_FILE_REGIONS:
        case FSCTL_QUERY_ALLOCATED_RANGES:
        case FSCTL_DUPLICATE_EXTENTS_TO_FILE:
        case FSCTL_CHECK_FOR_SECTION:
        case FSCTL_SET_PURGE_FAILURE_MODE:
        case FSCTL_BTRFS_GET_FILE_IDS:
        case FSCTL_BTRFS_CREATE_SUBVOL:
        case FSCTL_BTRFS_CREATE_SNAPSHOT:
        case FSCTL_BTRFS_GET_INODE_INFO:
        case FSCTL_BTRFS_SET_INODE_INFO:
        case FSCTL_BTRFS_MKNOD:
        case FSCTL_BTRFS_RECEIVED_SUBVOL:
        case FSCTL_BTRFS_GET_XATTRS:
        case FSCTL_BTRFS_SET_XATTR:
        case FSCTL_BTRFS_RESERVE_SUBVOL:
        case FSCTL_BTRFS_SEND_SUBVOL:
        case FSCTL_BTRFS_READ_SEND_BUFFER:
        case FSCTL_BTRFS_GET_CSUM_INFO:
            return true;

        default:
            return false;
    }
}

NTSTATUS fsctl_request(PDEVICE_OBJECT DeviceObject, PIRP* Pirp, uint32_t type) {
    PIRP Irp = *Pirp;
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    NTSTATUS Status;
    txn* t = NULL;
    void* answer;
    ULONG outlen;

    if (needs_file(type)) {
        fcb* fcb = IrpSp->FileObject ? IrpSp->FileObject->FsContext : NULL;

        if (!fcb || !IrpSp->FileObject->FsContext2 || fcb == fcb->Vcb->volume_fcb)
            return STATUS_INVALID_PARAMETER;

        // The folder that stands for a subvolume inside a snapshot is one object for all of them, in the root tree.
        // A change to it would go there.
        if (fcb == fcb->Vcb->dummy_fcb && type != FSCTL_BTRFS_GET_FILE_IDS && type != FSCTL_BTRFS_GET_INODE_INFO &&
            type != FSCTL_BTRFS_GET_XATTRS)
            return STATUS_ACCESS_DENIED;
    }

    if (IrpSp->FileObject && IrpSp->FileObject->FsContext) {
        device_extension* Vcb = DeviceObject->DeviceExtension;

        if (Vcb->type == VCB_TYPE_FS)
            FsRtlCheckOplock(fcb_oplock(IrpSp->FileObject->FsContext), Irp, NULL, NULL, NULL);
    }

    // Inside a transaction, the old state of the file is kept before a request that changes it.
    switch (type) {
        case FSCTL_SET_COMPRESSION:
        case FSCTL_SET_OBJECT_ID:
        case FSCTL_SET_REPARSE_POINT:
        case FSCTL_DELETE_REPARSE_POINT:
        case FSCTL_SET_OBJECT_ID_EXTENDED:
        case FSCTL_SET_SPARSE:
        case FSCTL_SET_ZERO_DATA:
        case FSCTL_SET_INTEGRITY_INFORMATION:
        case FSCTL_DUPLICATE_EXTENTS_TO_FILE:
            if (((device_extension*)DeviceObject->DeviceExtension)->type != VCB_TYPE_FS)
                break;

            // Each of these needs one of these rights, and a handle without them gets no note: the request refuses it.
            if (Irp->RequestorMode == UserMode && (!IrpSp->FileObject || !IrpSp->FileObject->FsContext2 ||
                !(((ccb*)IrpSp->FileObject->FsContext2)->access & (FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES))))
                break;

            Status = txf_before_change(IrpSp->FileObject, &t);
            if (!NT_SUCCESS(Status))
                return Status;

            break;

        // These two change what no note can put back.
        case FSCTL_BTRFS_SET_INODE_INFO:
        case FSCTL_BTRFS_SET_XATTR:
            if (((device_extension*)DeviceObject->DeviceExtension)->type != VCB_TYPE_FS)
                break;

            Status = txf_refuse(IrpSp->FileObject);
            if (!NT_SUCCESS(Status))
                return Status;

            break;

        default:
            break;
    }

    switch (type) {
        case FSCTL_REQUEST_OPLOCK_LEVEL_1:
        case FSCTL_REQUEST_OPLOCK_LEVEL_2:
        case FSCTL_REQUEST_BATCH_OPLOCK:
        case FSCTL_OPLOCK_BREAK_ACKNOWLEDGE:
        case FSCTL_OPBATCH_ACK_CLOSE_PENDING:
        case FSCTL_OPLOCK_BREAK_NOTIFY:
        case FSCTL_OPLOCK_BREAK_ACK_NO_2:
        case FSCTL_REQUEST_FILTER_OPLOCK:
        case FSCTL_REQUEST_OPLOCK:
            Status = fsctl_oplock(DeviceObject->DeviceExtension, Pirp);
            break;

        case FSCTL_LOCK_VOLUME:
            Status = may_manage_volume(Irp);
            if (NT_SUCCESS(Status))
                Status = lock_volume(DeviceObject->DeviceExtension, Irp);
            break;

        case FSCTL_UNLOCK_VOLUME:
            Status = unlock_volume(DeviceObject->DeviceExtension, Irp);
            break;

        case FSCTL_DISMOUNT_VOLUME:
            Status = may_manage_volume(Irp);
            if (NT_SUCCESS(Status))
                Status = dismount_volume(DeviceObject->DeviceExtension, false, Irp);
            break;

        case FSCTL_IS_VOLUME_MOUNTED:
            Status = is_volume_mounted(DeviceObject->DeviceExtension, Irp);
            break;

        case FSCTL_IS_PATHNAME_VALID:
            WARN("STUB: FSCTL_IS_PATHNAME_VALID\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_MARK_VOLUME_DIRTY:
            WARN("STUB: FSCTL_MARK_VOLUME_DIRTY\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_QUERY_RETRIEVAL_POINTERS:
            Status = query_retrieval_pointers(DeviceObject->DeviceExtension, Irp);
            break;

        // The kernel asks this before it uses the hibernation file, and gives up on an error.
        // btrfs has nothing to prepare. The headers also call it FSCTL_SET_BOOTLOADER_ACCESSED.
        case FSCTL_MARK_AS_SYSTEM_HIVE: {
            fcb* fcb = IrpSp->FileObject ? IrpSp->FileObject->FsContext : NULL;

            if (fcb && fcb->Header.Flags2 & FSRTL_FLAG2_IS_PAGING_FILE)
                Status = STATUS_SUCCESS;
            else
                Status = STATUS_INVALID_DEVICE_REQUEST;

            break;
        }

        case FSCTL_GET_COMPRESSION:
            Status = get_compression(Irp);
            break;

        case FSCTL_SET_COMPRESSION:
            Status = set_compression(Irp);
            break;

        case FSCTL_INVALIDATE_VOLUMES:
            Status = invalidate_volumes(Irp);
            break;

        case FSCTL_QUERY_FAT_BPB:
            WARN("STUB: FSCTL_QUERY_FAT_BPB\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_FILESYSTEM_GET_STATISTICS:
            Status = fs_get_statistics(Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information);
            break;

        case FSCTL_GET_NTFS_VOLUME_DATA:
            WARN("STUB: FSCTL_GET_NTFS_VOLUME_DATA\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_NTFS_FILE_RECORD:
            WARN("STUB: FSCTL_GET_NTFS_FILE_RECORD\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_VOLUME_BITMAP:
            WARN("STUB: FSCTL_GET_VOLUME_BITMAP\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_RETRIEVAL_POINTERS:
            Status = get_retrieval_pointers(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp,
                                            IrpSp->Parameters.FileSystemControl.Type3InputBuffer,
                                            IrpSp->Parameters.FileSystemControl.InputBufferLength,
                                            Irp->UserBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength,
                                            &Irp->IoStatus.Information);
            break;

        case FSCTL_MOVE_FILE:
            WARN("STUB: FSCTL_MOVE_FILE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_IS_VOLUME_DIRTY:
            Status = is_volume_dirty(DeviceObject->DeviceExtension, Irp);
            break;

        case FSCTL_QUERY_PERSISTENT_VOLUME_STATE:
            Status = query_persistent_volume_state(Irp);
            break;

        case FSCTL_ALLOW_EXTENDED_DASD_IO:
            Status = allow_extended_dasd_io(DeviceObject->DeviceExtension, IrpSp->FileObject);
            break;

        case FSCTL_FIND_FILES_BY_SID:
            WARN("STUB: FSCTL_FIND_FILES_BY_SID\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_OBJECT_ID:
            WARN("STUB: FSCTL_SET_OBJECT_ID\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_OBJECT_ID:
            Status = get_object_id(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength,
                                   &Irp->IoStatus.Information);
            break;

        case FSCTL_DELETE_OBJECT_ID:
            WARN("STUB: FSCTL_DELETE_OBJECT_ID\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_REPARSE_POINT:
            Status = set_reparse_point(Irp);
            break;

        case FSCTL_GET_REPARSE_POINT:
            Status = get_reparse_point(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                       IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information);
            break;

        case FSCTL_DELETE_REPARSE_POINT:
            Status = delete_reparse_point(Irp);
            break;

        case FSCTL_ENUM_USN_DATA:
            WARN("STUB: FSCTL_ENUM_USN_DATA\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SECURITY_ID_CHECK:
            WARN("STUB: FSCTL_SECURITY_ID_CHECK\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_READ_USN_JOURNAL:
            WARN("STUB: FSCTL_READ_USN_JOURNAL\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_OBJECT_ID_EXTENDED:
            WARN("STUB: FSCTL_SET_OBJECT_ID_EXTENDED\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_CREATE_OR_GET_OBJECT_ID:
            Status = get_object_id(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength,
                                   &Irp->IoStatus.Information);
            break;

        case FSCTL_SET_SPARSE:
            Status = set_sparse(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_SET_ZERO_DATA:
            Status = set_zero_data(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                   IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_QUERY_FILE_REGIONS:
            Status = query_file_regions(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                        IrpSp->Parameters.FileSystemControl.InputBufferLength,
                                        IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information);
            break;

        case FSCTL_QUERY_ALLOCATED_RANGES:
            Status = query_ranges(IrpSp->FileObject, Irp, IrpSp->Parameters.FileSystemControl.Type3InputBuffer,
                                  IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp->UserBuffer,
                                  IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information);
            break;

        case FSCTL_ENABLE_UPGRADE:
            WARN("STUB: FSCTL_ENABLE_UPGRADE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_ENCRYPTION:
            WARN("STUB: FSCTL_SET_ENCRYPTION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_ENCRYPTION_FSCTL_IO:
            WARN("STUB: FSCTL_ENCRYPTION_FSCTL_IO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_WRITE_RAW_ENCRYPTED:
            WARN("STUB: FSCTL_WRITE_RAW_ENCRYPTED\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_READ_RAW_ENCRYPTED:
            WARN("STUB: FSCTL_READ_RAW_ENCRYPTED\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_CREATE_USN_JOURNAL:
            WARN("STUB: FSCTL_CREATE_USN_JOURNAL\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_PURGE_FAILURE_MODE:
            Status = set_purge_failure_mode(Irp);
            break;

        case FSCTL_READ_FILE_USN_DATA:
            Status = usn_request(Irp, FSCTL_READ_FILE_USN_DATA);
            break;

        case FSCTL_WRITE_USN_CLOSE_RECORD:
            Status = usn_request(Irp, FSCTL_WRITE_USN_CLOSE_RECORD);
            break;

        case FSCTL_EXTEND_VOLUME:
            WARN("STUB: FSCTL_EXTEND_VOLUME\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_QUERY_USN_JOURNAL:
            Status = usn_request(Irp, FSCTL_QUERY_USN_JOURNAL);
            break;

        case FSCTL_DELETE_USN_JOURNAL:
            WARN("STUB: FSCTL_DELETE_USN_JOURNAL\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_MARK_HANDLE:
            WARN("STUB: FSCTL_MARK_HANDLE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SIS_COPYFILE:
            WARN("STUB: FSCTL_SIS_COPYFILE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SIS_LINK_FILES:
            WARN("STUB: FSCTL_SIS_LINK_FILES\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_RECALL_FILE:
            WARN("STUB: FSCTL_RECALL_FILE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_READ_FROM_PLEX:
            WARN("STUB: FSCTL_READ_FROM_PLEX\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_FILE_PREFETCH:
            WARN("STUB: FSCTL_FILE_PREFETCH\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

#if _WIN32_WINNT >= 0x0600
        case FSCTL_MAKE_MEDIA_COMPATIBLE:
            WARN("STUB: FSCTL_MAKE_MEDIA_COMPATIBLE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_DEFECT_MANAGEMENT:
            WARN("STUB: FSCTL_SET_DEFECT_MANAGEMENT\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_QUERY_SPARING_INFO:
            WARN("STUB: FSCTL_QUERY_SPARING_INFO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_QUERY_ON_DISK_VOLUME_INFO:
            WARN("STUB: FSCTL_QUERY_ON_DISK_VOLUME_INFO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_VOLUME_COMPRESSION_STATE:
            WARN("STUB: FSCTL_SET_VOLUME_COMPRESSION_STATE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_MODIFY_RM:
            Status = STATUS_SUCCESS; // Asks for a bigger transaction log, and we have none.
            break;

        case FSCTL_TXFS_QUERY_RM_INFORMATION:
            Status = query_txf_log(Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength,
                                   &Irp->IoStatus.Information);
            break;

        case FSCTL_TXFS_ROLLFORWARD_REDO:
            WARN("STUB: FSCTL_TXFS_ROLLFORWARD_REDO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_ROLLFORWARD_UNDO:
            WARN("STUB: FSCTL_TXFS_ROLLFORWARD_UNDO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_START_RM:
            WARN("STUB: FSCTL_TXFS_START_RM\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_SHUTDOWN_RM:
            WARN("STUB: FSCTL_TXFS_SHUTDOWN_RM\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_READ_BACKUP_INFORMATION:
            WARN("STUB: FSCTL_TXFS_READ_BACKUP_INFORMATION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_WRITE_BACKUP_INFORMATION:
            WARN("STUB: FSCTL_TXFS_WRITE_BACKUP_INFORMATION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_CREATE_SECONDARY_RM:
            WARN("STUB: FSCTL_TXFS_CREATE_SECONDARY_RM\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_GET_METADATA_INFO:
            WARN("STUB: FSCTL_TXFS_GET_METADATA_INFO\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_GET_TRANSACTED_VERSION:
            WARN("STUB: FSCTL_TXFS_GET_TRANSACTED_VERSION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_SAVEPOINT_INFORMATION:
            WARN("STUB: FSCTL_TXFS_SAVEPOINT_INFORMATION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_CREATE_MINIVERSION:
            WARN("STUB: FSCTL_TXFS_CREATE_MINIVERSION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_CHECK_FOR_SECTION:
            Status = check_for_section(IrpSp->FileObject);
            break;

        case FSCTL_TXFS_TRANSACTION_ACTIVE:
            WARN("STUB: FSCTL_TXFS_TRANSACTION_ACTIVE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_ZERO_ON_DEALLOCATION:
            WARN("STUB: FSCTL_SET_ZERO_ON_DEALLOCATION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_REPAIR:
            WARN("STUB: FSCTL_SET_REPAIR\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_REPAIR:
            WARN("STUB: FSCTL_GET_REPAIR\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_WAIT_FOR_REPAIR:
            WARN("STUB: FSCTL_WAIT_FOR_REPAIR\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_INITIATE_REPAIR:
            WARN("STUB: FSCTL_INITIATE_REPAIR\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_CSC_INTERNAL:
            WARN("STUB: FSCTL_CSC_INTERNAL\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SHRINK_VOLUME:
            WARN("STUB: FSCTL_SHRINK_VOLUME\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_SET_SHORT_NAME_BEHAVIOR:
            WARN("STUB: FSCTL_SET_SHORT_NAME_BEHAVIOR\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_DFSR_SET_GHOST_HANDLE_STATE:
            WARN("STUB: FSCTL_DFSR_SET_GHOST_HANDLE_STATE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_LIST_TRANSACTION_LOCKED_FILES:
            WARN("STUB: FSCTL_TXFS_LIST_TRANSACTION_LOCKED_FILES\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_LIST_TRANSACTIONS:
            WARN("STUB: FSCTL_TXFS_LIST_TRANSACTIONS\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_QUERY_PAGEFILE_ENCRYPTION:
            WARN("STUB: FSCTL_QUERY_PAGEFILE_ENCRYPTION\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_RESET_VOLUME_ALLOCATION_HINTS:
            WARN("STUB: FSCTL_RESET_VOLUME_ALLOCATION_HINTS\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_TXFS_READ_BACKUP_INFORMATION2:
            WARN("STUB: FSCTL_TXFS_READ_BACKUP_INFORMATION2\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_CSV_CONTROL:
            WARN("STUB: FSCTL_CSV_CONTROL\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;
#endif
        // TRACE rather than WARN because Windows 10 spams this undocumented fsctl
        case FSCTL_QUERY_VOLUME_CONTAINER_STATE:
            TRACE("STUB: FSCTL_QUERY_VOLUME_CONTAINER_STATE\n");
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;

        case FSCTL_GET_INTEGRITY_INFORMATION:
            Status = get_integrity_information(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                               IrpSp->Parameters.FileSystemControl.OutputBufferLength);

            if (NT_SUCCESS(Status))
                Irp->IoStatus.Information = sizeof(FSCTL_GET_INTEGRITY_INFORMATION_BUFFER);
            break;

        case FSCTL_SET_INTEGRITY_INFORMATION:
            Status = set_integrity_information(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength);
            break;

        case FSCTL_DUPLICATE_EXTENTS_TO_FILE:
            Status = duplicate_extents(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                       IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_GET_FILE_IDS:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, get_file_ids(IrpSp->FileObject, answer, outlen));
            break;

        case FSCTL_BTRFS_CREATE_SUBVOL:
            Status = create_subvol(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_CREATE_SNAPSHOT:
            Status = create_snapshot(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_GET_INODE_INFO:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, get_inode_info(IrpSp->FileObject, answer, outlen));
            break;

        case FSCTL_BTRFS_SET_INODE_INFO:
            Status = set_inode_info(IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_GET_DEVICES:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, get_devices(DeviceObject->DeviceExtension, answer, outlen));
            break;

        case FSCTL_BTRFS_GET_USAGE:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, get_usage(DeviceObject->DeviceExtension, answer, outlen, Irp));
            break;

        case FSCTL_BTRFS_START_BALANCE:
            Status = start_balance(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_QUERY_BALANCE:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, query_balance(DeviceObject->DeviceExtension, answer, outlen));
            break;

        case FSCTL_BTRFS_PAUSE_BALANCE:
            Status = pause_balance(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_RESUME_BALANCE:
            Status = resume_balance(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_STOP_BALANCE:
            Status = stop_balance(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_ADD_DEVICE:
            Status = add_device(DeviceObject->DeviceExtension, Irp, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_REMOVE_DEVICE:
            Status = remove_device(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp->RequestorMode);
            break;

#ifdef COUNT_SPACE_SAVES
        case CTL_CODE(FILE_DEVICE_UNKNOWN, 0x8f0, METHOD_BUFFERED, FILE_ANY_ACCESS): // tests/free-space-once
            if (IrpSp->Parameters.FileSystemControl.OutputBufferLength < sizeof(space_saves)) {
                Status = STATUS_BUFFER_TOO_SMALL;
                break;
            }

            RtlCopyMemory(Irp->AssociatedIrp.SystemBuffer, space_saves, sizeof(space_saves));
            Irp->IoStatus.Information = sizeof(space_saves);
            Status = STATUS_SUCCESS;
            break;
#endif

        case FSCTL_BTRFS_GET_UUID:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, query_uuid(DeviceObject->DeviceExtension, answer, outlen));
            break;

        case FSCTL_BTRFS_START_SCRUB:
            Status = start_scrub(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_QUERY_SCRUB:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status))
                Status = answer_end(Irp, answer, outlen, query_scrub(DeviceObject->DeviceExtension, Irp->RequestorMode, answer, outlen));
            break;

        case FSCTL_BTRFS_PAUSE_SCRUB:
            Status = pause_scrub(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_RESUME_SCRUB:
            Status = resume_scrub(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_STOP_SCRUB:
            Status = stop_scrub(DeviceObject->DeviceExtension, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_RESET_STATS:
            Status = reset_stats(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_MKNOD:
            Status = mknod(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_RECEIVED_SUBVOL:
            Status = recvd_subvol(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                  IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_GET_XATTRS:
            Status = fsctl_get_xattrs(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                      IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information, Irp->RequestorMode);
            break;

        case FSCTL_BTRFS_SET_XATTR:
            Status = fsctl_set_xattr(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                     IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_RESERVE_SUBVOL:
            Status = reserve_subvol(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp);
            break;

        case FSCTL_BTRFS_FIND_SUBVOL:
            Status = find_subvol(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength,
                                 Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.OutputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_SEND_SUBVOL:
            Status = send_subvol(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer, IrpSp->Parameters.FileSystemControl.InputBufferLength,
                                 IrpSp->FileObject, Irp);
            break;

        case FSCTL_BTRFS_READ_SEND_BUFFER:
            outlen = IrpSp->Parameters.FileSystemControl.OutputBufferLength;
            Status = answer_start(&outlen, &answer);
            if (NT_SUCCESS(Status)) {
                Status = read_send_buffer(DeviceObject->DeviceExtension, IrpSp->FileObject, answer, outlen, &Irp->IoStatus.Information, Irp->RequestorMode);
                Status = answer_end(Irp, answer, NT_SUCCESS(Status) ? (ULONG)Irp->IoStatus.Information : 0, Status);
            }
            break;

        case FSCTL_BTRFS_SET_DEFAULT_SUBVOL:
            Status = set_default_subvol(DeviceObject->DeviceExtension, Irp->RequestorMode, Irp);
            break;

        case FSCTL_BTRFS_RESIZE:
            Status = resize_device(DeviceObject->DeviceExtension, Irp->AssociatedIrp.SystemBuffer,
                                   IrpSp->Parameters.FileSystemControl.InputBufferLength, Irp);
            break;

        case FSCTL_BTRFS_GET_CSUM_INFO:
            Status = get_csum_info(DeviceObject->DeviceExtension, IrpSp->FileObject, Irp->AssociatedIrp.SystemBuffer,
                                   IrpSp->Parameters.FileSystemControl.OutputBufferLength, &Irp->IoStatus.Information,
                                   Irp->RequestorMode);
            break;

        default:
            WARN("unknown control code %lx (DeviceType = %lx, Access = %lx, Function = %lx, Method = %lx)\n",
                          IrpSp->Parameters.FileSystemControl.FsControlCode, (IrpSp->Parameters.FileSystemControl.FsControlCode & 0xff0000) >> 16,
                          (IrpSp->Parameters.FileSystemControl.FsControlCode & 0xc000) >> 14, (IrpSp->Parameters.FileSystemControl.FsControlCode & 0x3ffc) >> 2,
                          IrpSp->Parameters.FileSystemControl.FsControlCode & 0x3);
            Status = STATUS_INVALID_DEVICE_REQUEST;
            break;
    }

    txf_after_change(t);

    return Status;
}
