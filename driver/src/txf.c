// File transactions: a group of file changes that all happen, or none does.
// The design is in docs/transactions.md.
//
// Each change is made at once. Before it, a note that says how to undo it goes into the
// transaction's undo folder, \$Txf\NUMBER, as an extended attribute. Deleted files are moved
// there, and changed files get a copy there that shares their data.

#include "btrfs_drv.h"
#include "crc32c.h"

#define NOTE_PREFIX "trusted.txf."
#define NOTE_DONE "trusted.txf.done"
#define UNDO_FOLDER "$Txf"
#define SUBVOL_ROOT_INODE 0x100
#define MAX_PATH_BYTES 1900 // a note has two paths and must fit in one tree item

enum { NOTE_CREATED = 1, NOTE_MOVED = 2, NOTE_SAVED = 3 };

#pragma pack(push, 1)
typedef struct {
    uint8_t type;
    uint16_t path_len;
    uint16_t old_path_len;
    char paths[1];         // where the file is, then where it was (moved only)
} txf_note;
#pragma pack(pop)

// A note names a file by its path from the top of the subvolume, in UTF-8 with '/' between the names.
// A number would not do: a move to another folder gives the file, and all it holds, new inode numbers.
// The notes are undone last to first, so each path is right again when its turn comes.

// mingw's headers lack this part of KTM's interface for drivers.
typedef struct _KENLISTMENT* PKENLISTMENT;
typedef NTSTATUS (NTAPI *PTM_RM_NOTIFICATION)(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg);
NTSYSAPI NTSTATUS NTAPI TmEnableCallbacks(PVOID rm, PTM_RM_NOTIFICATION callback, PVOID rm_context);
NTSYSAPI NTSTATUS NTAPI TmPrePrepareComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmPrepareComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmCommitComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmRollbackComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);

static ERESOURCE txf_lock; // the list of transactions and their handles; nothing is taken inside but KTM
static LIST_ENTRY txf_list;
static HANDLE txf_tm, txf_rm;
static void* txf_rm_object;

#ifdef TXF_LOG
static void txf_log(const char* text) {
    for (const char* c = text; *c; c++) {
        for (unsigned int i = 0; i < 10000 && !(__inbyte(0x3fd) & 0x20); i++) { }
        __outbyte(0x3f8, *c);
    }
}
#endif

void txf_init(void) {
    ExInitializeResourceLite(&txf_lock);
    InitializeListHead(&txf_list);
}

static void txf_free(txn* t) {
    if (t->enlistment)
        ZwClose(t->enlistment);

    if (t->object)
        ObDereferenceObject(t->object);

    ExFreePool(t);
}

void txf_release(txn* t) {
    if (t && InterlockedDecrement(&t->refcount) == 0)
        txf_free(t);
}

bool txf_enter(txn* t) {
    return ExAcquireRundownProtection(&t->rundown);
}

void txf_leave(txn* t) {
    ExReleaseRundownProtection(&t->rundown);
}

static void ascii_to_names(const char* text, ANSI_STRING* utf8, UNICODE_STRING* name, WCHAR* buffer) {
    USHORT len = (USHORT)strlen(text);

    for (USHORT i = 0; i < len; i++)
        buffer[i] = text[i];

    utf8->Buffer = (char*)text;
    utf8->Length = utf8->MaximumLength = len;
    name->Buffer = buffer;
    name->Length = name->MaximumLength = len * sizeof(WCHAR);
}

static void touch_folder(fcb* dir, int64_t name_bytes) {
    LARGE_INTEGER time;
    struct btrfs_timespec now;

    KeQuerySystemTime(&time);
    win_time_to_unix(time, &now);

    ExAcquireResourceExclusiveLite(dir->Header.Resource, true);
    dir->inode_item.size += name_bytes * 2;
    dir->inode_item.transid = dir->Vcb->superblock.generation;
    dir->inode_item.sequence++;
    dir->inode_item.ctime = dir->inode_item.mtime = now;
    dir->inode_item_changed = true;
    ExReleaseResourceLite(dir->Header.Resource);

    mark_fcb_dirty(dir);
}

// Gives fcb a name in parent, and hands fcb over to that name. The caller holds tree_lock.
static NTSTATUS add_name(file_ref* parent, fcb* fcb, const char* text, file_ref** pfr) {
    NTSTATUS Status;
    ANSI_STRING utf8;
    UNICODE_STRING name;
    WCHAR buffer[32];
    dir_child* dc;
    file_ref* fr;

    ascii_to_names(text, &utf8, &name, buffer);

    fr = create_fileref(fcb->Vcb);
    if (!fr)
        return STATUS_INSUFFICIENT_RESOURCES;

    fr->fcb = fcb;
    fr->created = true;

    ExAcquireResourceExclusiveLite(&parent->fcb->nonpaged->dir_children_lock, true);

    Status = add_dir_child(parent->fcb, fcb->inode, false, &utf8, &name, fcb->type, &dc, NULL);
    if (!NT_SUCCESS(Status)) {
        ExReleaseResourceLite(&parent->fcb->nonpaged->dir_children_lock);
        fcb->deleted = true;
        reap_fileref(fcb->Vcb, fr);
        return Status;
    }

    fr->parent = parent;
    increase_fileref_refcount(parent);
    fr->dc = dc;
    dc->fileref = fr;

    if (fcb->type == BTRFS_FT_DIR)
        fcb->fileref = fr;

    InsertTailList(&parent->children, &fr->list_entry);
    ExReleaseResourceLite(&parent->fcb->nonpaged->dir_children_lock);

    touch_folder(parent->fcb, utf8.Length);
    mark_fileref_dirty(fr);

    *pfr = fr;

    return STATUS_SUCCESS;
}

static NTSTATUS open_child(device_extension* Vcb, file_ref* parent, char* utf8, USHORT len, file_ref** pfr) {
    NTSTATUS Status;
    UNICODE_STRING name;
    ULONG chars;

    Status = utf8_to_utf16(NULL, 0, &chars, utf8, len);
    if (!NT_SUCCESS(Status))
        return Status;

    name.Buffer = ExAllocatePoolWithTag(PagedPool, chars + sizeof(WCHAR), ALLOC_TAG);
    if (!name.Buffer)
        return STATUS_INSUFFICIENT_RESOURCES;

    utf8_to_utf16(name.Buffer, chars, &chars, utf8, len);
    name.Length = name.MaximumLength = (USHORT)chars;

    Status = open_fileref_child(Vcb, parent, &name, true, true, false, PagedPool, pfr, NULL);

    ExFreePool(name.Buffer);

    if (NT_SUCCESS(Status) && (*pfr)->deleted) {
        free_fileref(*pfr);
        Status = STATUS_OBJECT_NAME_NOT_FOUND;
    }

    return Status;
}

// The path of a file for a note. The caller holds fileref_lock, so no name changes meanwhile.
NTSTATUS txf_path(file_ref* fileref, ANSI_STRING* path) {
    file_ref* fr;
    ULONG len = 0;
    char* at;

    path->Buffer = NULL;
    path->Length = path->MaximumLength = 0;

    for (fr = fileref; fr->fcb->inode != SUBVOL_ROOT_INODE; fr = fr->parent) {
        if (fr->fcb->ads || fr->deleted || !fr->dc || !fr->parent || fr->parent->fcb->subvol != fileref->fcb->subvol)
            return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

        len += fr->dc->utf8.Length + 1;
    }

    if (len == 0 || len > MAX_PATH_BYTES)
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    len--;

    path->Buffer = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
    if (!path->Buffer)
        return STATUS_INSUFFICIENT_RESOURCES;

    at = path->Buffer + len;

    for (fr = fileref; fr->fcb->inode != SUBVOL_ROOT_INODE; fr = fr->parent) {
        at -= fr->dc->utf8.Length;
        RtlCopyMemory(at, fr->dc->utf8.Buffer, fr->dc->utf8.Length);

        if (at > path->Buffer)
            *--at = '/';
    }

    path->Length = path->MaximumLength = (USHORT)len;

    return STATUS_SUCCESS;
}

// Opens what a path names. The caller holds tree_lock and fileref_lock.
static NTSTATUS open_path(device_extension* Vcb, root* subvol, char* path, USHORT len, file_ref** pfr) {
    NTSTATUS Status;
    file_ref* fr;
    USHORT at = 0;

    Status = open_fileref_by_inode(Vcb, subvol, SUBVOL_ROOT_INODE, &fr, NULL);
    if (!NT_SUCCESS(Status))
        return Status;

    while (at < len) {
        file_ref* child;
        USHORT end = at;

        while (end < len && path[end] != '/')
            end++;

        Status = fr->fcb->type == BTRFS_FT_DIR ? open_child(Vcb, fr, path + at, end - at, &child) : STATUS_OBJECT_PATH_NOT_FOUND;
        free_fileref(fr);

        if (!NT_SUCCESS(Status))
            return Status;

        fr = child;
        at = end + 1;
    }

    *pfr = fr;

    return STATUS_SUCCESS;
}

// Where the last name of a path starts.
static USHORT name_start(char* path, USHORT len) {
    USHORT at = len;

    while (at > 0 && path[at - 1] != '/')
        at--;

    return at;
}

// Opens the folder `text` in parent, and makes it first if it is not there.
static NTSTATUS open_or_make_folder(device_extension* Vcb, file_ref* parent, const char* text, file_ref** pfr) {
    NTSTATUS Status;
    fcb* fcb;

    Status = open_child(Vcb, parent, (char*)text, (USHORT)strlen(text), pfr);
    if (Status != STATUS_OBJECT_NAME_NOT_FOUND)
        return Status;

    Status = create_directory_fcb(Vcb, parent->fcb->subvol, parent->fcb, &fcb);
    if (!NT_SUCCESS(Status))
        return Status;

    fcb->atts = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    fcb->atts_changed = true;

    return add_name(parent, fcb, text, pfr);
}

// The undo folder of t. A transaction stays in one subvolume: a file can't be moved to another one.
static NTSTATUS undo_folder(txn* t, root* subvol, file_ref** pdir) {
    NTSTATUS Status = STATUS_SUCCESS;
    device_extension* Vcb = t->Vcb;
    file_ref *top = NULL, *all = NULL;
    char name[20];

    KeWaitForSingleObject(&t->mutex, Executive, KernelMode, false, NULL);

    if (!t->dir) {
        Status = open_fileref_by_inode(Vcb, subvol, SUBVOL_ROOT_INODE, &top, NULL);
        if (!NT_SUCCESS(Status))
            goto end;

        Status = open_or_make_folder(Vcb, top, UNDO_FOLDER, &all);
        if (!NT_SUCCESS(Status))
            goto end;

        _snprintf(name, sizeof(name), "%016I64x", t->id);

        Status = open_or_make_folder(Vcb, all, name, &t->dir);
        if (!NT_SUCCESS(Status))
            goto end;
    }

    if (t->dir->fcb->subvol != subvol)
        Status = STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

end:
    if (all)
        free_fileref(all);

    if (top)
        free_fileref(top);

    *pdir = t->dir;

    KeReleaseMutex(&t->mutex, false);

    return Status;
}

static bool is_note(xattr* xa, uint32_t* seq) {
    static const USHORT prefix = sizeof(NOTE_PREFIX) - 1;
    uint32_t n = 0;

    if (xa->valuelen < offsetof(txf_note, paths) || xa->namelen != prefix + 8 || RtlCompareMemory(xa->data, NOTE_PREFIX, prefix) != prefix)
        return false;

    for (USHORT i = prefix; i < xa->namelen; i++) {
        char c = xa->data[i];

        if (c >= '0' && c <= '9')
            n = (n << 4) | (uint32_t)(c - '0');
        else if (c >= 'a' && c <= 'f')
            n = (n << 4) | (uint32_t)(c - 'a' + 10);
        else
            return false;
    }

    *seq = n;

    return true;
}

static NTSTATUS add_xattr(fcb* fcb, const char* name, const void* value, USHORT valuelen) {
    USHORT namelen = (USHORT)strlen(name);
    xattr* xa = ExAllocatePoolWithTag(PagedPool, offsetof(xattr, data[0]) + namelen + valuelen, ALLOC_TAG);

    if (!xa)
        return STATUS_INSUFFICIENT_RESOURCES;

    xa->namelen = namelen;
    xa->valuelen = valuelen;
    xa->dirty = true;
    RtlCopyMemory(xa->data, name, namelen);
    RtlCopyMemory(xa->data + namelen, value, valuelen);

    InsertTailList(&fcb->xattrs, &xa->list_entry);
    fcb->xattrs_changed = true;
    mark_fcb_dirty(fcb);

    return STATUS_SUCCESS;
}

// Writes a note. The caller holds tree_lock since before the change, so one save has both.
static NTSTATUS add_note(txn* t, uint32_t seq, uint8_t type, ANSI_STRING* path, ANSI_STRING* old_path) {
    NTSTATUS Status;
    char xname[sizeof(NOTE_PREFIX) + 8];
    USHORT len = (USHORT)(offsetof(txf_note, paths) + path->Length + (old_path ? old_path->Length : 0));
    txf_note* note = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);

    if (!note)
        return STATUS_INSUFFICIENT_RESOURCES;

    note->type = type;
    note->path_len = path->Length;
    note->old_path_len = old_path ? old_path->Length : 0;
    RtlCopyMemory(note->paths, path->Buffer, path->Length);

    if (old_path)
        RtlCopyMemory(note->paths + path->Length, old_path->Buffer, old_path->Length);

    _snprintf(xname, sizeof(xname), NOTE_PREFIX "%08x", seq);

    KeWaitForSingleObject(&t->mutex, Executive, KernelMode, false, NULL);
    Status = add_xattr(t->dir->fcb, xname, note, len);
    t->counts[type]++;
    KeReleaseMutex(&t->mutex, false);

    ExFreePool(note);

    return Status;
}

static uint32_t next_seq(txn* t) {
    return (uint32_t)InterlockedIncrement(&t->seq);
}

// A new file, folder or hard link. The caller holds tree_lock and fileref_lock.
NTSTATUS txf_note_created(txn* t, file_ref* fileref, bool new_file) {
    NTSTATUS Status;
    file_ref* dir;
    ANSI_STRING path;

    Status = txf_path(fileref, &path);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = undo_folder(t, fileref->fcb->subvol, &dir);

    if (NT_SUCCESS(Status)) {
        fileref->fcb->txn_id = t->id;

        // A new file needs no copy of its old state.
        if (new_file)
            fileref->fcb->txn_saved = t->id;

        Status = add_note(t, next_seq(t), NOTE_CREATED, &path, NULL);
    }

    ExFreePool(path.Buffer);

    return Status;
}

// A file that has a new name or folder. The caller holds tree_lock and fileref_lock.
NTSTATUS txf_note_moved(txn* t, file_ref* fileref, ANSI_STRING* old_path) {
    NTSTATUS Status;
    file_ref* dir;
    ANSI_STRING path;

    Status = txf_path(fileref, &path);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = undo_folder(t, fileref->fcb->subvol, &dir);

    if (NT_SUCCESS(Status))
        Status = add_note(t, next_seq(t), NOTE_MOVED, &path, old_path);

    ExFreePool(path.Buffer);

    return Status;
}

// Takes a file away without deleting it: it moves into the undo folder.
// The caller holds tree_lock, and fileref_lock exclusively.
NTSTATUS txf_park(txn* t, file_ref* fileref, PIRP Irp) {
    NTSTATUS Status;
    file_ref* dir;
    uint32_t seq;
    char text[12];
    ANSI_STRING utf8, path, old_path;
    UNICODE_STRING name;
    WCHAR buffer[12];

    Status = txf_path(fileref, &old_path);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = undo_folder(t, fileref->fcb->subvol, &dir);
    if (!NT_SUCCESS(Status)) {
        ExFreePool(old_path.Buffer);
        return Status;
    }

    seq = next_seq(t);
    _snprintf(text, sizeof(text), "%08x", seq);
    ascii_to_names(text, &utf8, &name, buffer);

    increase_fileref_refcount(dir);

    ExAcquireResourceExclusiveLite(fileref->fcb->Header.Resource, true);
    Status = move_across_directories(fileref, NULL, dir, &utf8, &name, Irp);
    ExReleaseResourceLite(fileref->fcb->Header.Resource);

    if (NT_SUCCESS(Status)) {
        fileref->fcb->txn_id = t->id;

        Status = txf_path(fileref, &path);

        if (NT_SUCCESS(Status)) {
            Status = add_note(t, seq, NOTE_MOVED, &path, &old_path);
            ExFreePool(path.Buffer);
        }
    } else
        free_fileref(dir);

    ExFreePool(old_path.Buffer);

    return Status;
}

// Gives to_fcb the data of from_fcb, without copying it: both then point at the same blocks.
static NTSTATUS share_extents(struct _fcb* from_fcb, struct _fcb* to_fcb) {
    device_extension* Vcb = from_fcb->Vcb;
    LIST_ENTRY* le;

    for (le = from_fcb->extents.Flink; le != &from_fcb->extents; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);
        extent* ext2;

        if (ext->ignore)
            continue;

        ext2 = ExAllocatePoolWithTag(PagedPool, offsetof(extent, extent_data) + ext->datalen, ALLOC_TAG);
        if (!ext2)
            return STATUS_INSUFFICIENT_RESOURCES;

        ext2->offset = ext->offset;
        ext2->datalen = ext->datalen;
        RtlCopyMemory(&ext2->extent_data, &ext->extent_data, ext->datalen);
        ext2->unique = false;
        ext2->ignore = false;
        ext2->inserted = true;
        ext2->ondisk = ext2->indexed = ext2->dead = ext2->csum_saved = false;
        ext2->changed.Flink = NULL;
        ext2->csum = NULL;

        if (ext->csum) {
            ULONG len = (ULONG)(ext->extent_data.compression == BTRFS_COMPRESS_NONE ? ext->extent_data.num_bytes : ext->extent_data.disk_num_bytes);

            len = (len * sizeof(uint32_t)) >> Vcb->sector_shift;

            ext2->csum = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
            if (!ext2->csum) {
                ExFreePool(ext2);
                return STATUS_INSUFFICIENT_RESOURCES;
            }

            RtlCopyMemory(ext2->csum, ext->csum, len);
        }

        InsertTailList(&to_fcb->extents, &ext2->list_entry);

        if ((ext->extent_data.type == BTRFS_FILE_EXTENT_REG || ext->extent_data.type == BTRFS_FILE_EXTENT_PREALLOC) &&
            ext->extent_data.disk_num_bytes != 0) {
            NTSTATUS Status;
            chunk* c = get_chunk_from_address(Vcb, ext->extent_data.disk_bytenr);

            if (!c)
                return STATUS_INTERNAL_ERROR;

            Status = update_changed_extent_ref(Vcb, c, ext->extent_data.disk_bytenr, ext->extent_data.disk_num_bytes, to_fcb->subvol->id,
                                               to_fcb->inode, ext->offset - ext->extent_data.offset, 1,
                                               to_fcb->inode_item.flags & BTRFS_INODE_NODATASUM, false, NULL, NULL);
            if (!NT_SUCCESS(Status))
                return Status;

            // The file must not write into these blocks in place any more.
            ext->unique = false;
        }
    }

    to_fcb->extents_changed = true;
    to_fcb->rewrite_extents = true;
    to_fcb->no_log = true;

    return STATUS_SUCCESS;
}

static void replace_string(ANSI_STRING* to, ANSI_STRING* from) {
    if (to->Buffer)
        ExFreePool(to->Buffer);

    *to = *from;
    from->Buffer = NULL;
    from->Length = from->MaximumLength = 0;
}

// Keeps a copy of a file before a transaction changes it for the first time.
// The caller holds tree_lock, and no lock of the file.
NTSTATUS txf_save(txn* t, file_ref* fileref) {
    NTSTATUS Status;
    fcb *fcb = fileref->fcb, *copy = NULL;
    file_ref *dir, *fr = NULL;
    device_extension* Vcb = fcb->Vcb;
    uint32_t seq;
    char text[12];
    ANSI_STRING path;
    LIST_ENTRY* le;
    IO_STATUS_BLOCK iosb;

    if (fcb->txn_saved == t->id)
        return STATUS_SUCCESS;

    if (fcb->ads || fcb == Vcb->volume_fcb || fcb == Vcb->dummy_fcb || fcb->Header.Flags2 & FSRTL_FLAG2_IS_PAGING_FILE ||
        (fcb->type != BTRFS_FT_REG_FILE && fcb->type != BTRFS_FT_DIR))
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    Status = undo_folder(t, fcb->subvol, &dir);
    if (!NT_SUCCESS(Status))
        return Status;

    ExAcquireResourceSharedLite(&Vcb->fileref_lock, true);
    Status = txf_path(fileref, &path);
    ExReleaseResourceLite(&Vcb->fileref_lock);

    if (!NT_SUCCESS(Status))
        return Status;

    // What other programs wrote before us belongs to the old state.
    if (fcb->type == BTRFS_FT_REG_FILE && fcb->nonpaged->segment_object.DataSectionObject)
        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb->txn_saved == t->id) {
        Status = STATUS_SUCCESS;
        goto end;
    }

    Status = duplicate_fcb(fcb, &copy);
    if (!NT_SUCCESS(Status)) {
        copy = NULL;
        goto end;
    }

    // duplicate_fcb copies the list of extents, but takes no share in their blocks.
    while (!IsListEmpty(&copy->extents)) {
        extent* ext = CONTAINING_RECORD(RemoveHeadList(&copy->extents), extent, list_entry);

        if (ext->csum)
            ExFreePool(ext->csum);

        ExFreePool(ext);
    }

    while (!IsListEmpty(&copy->hardlinks)) {
        hardlink* hl = CONTAINING_RECORD(RemoveHeadList(&copy->hardlinks), hardlink, list_entry);

        ExFreePool(hl->name.Buffer);
        ExFreePool(hl->utf8.Buffer);
        ExFreePool(hl);
    }

    copy->subvol = fcb->subvol;
    copy->inode = InterlockedIncrement64(&fcb->subvol->lastinode);
    copy->hash = calc_crc32c(0xffffffff, (uint8_t*)&copy->inode, sizeof(uint64_t));
    copy->inode_item.nlink = 1;
    copy->inode_item.generation = copy->inode_item.transid = Vcb->superblock.generation;
    copy->created = true;
    copy->sd_dirty = !!copy->sd;
    copy->atts_changed = true;
    copy->reparse_xattr_changed = !!copy->reparse_xattr.Buffer;
    copy->ea_changed = !!copy->ea_xattr.Buffer;
    copy->ealen = fcb->ealen;
    copy->xattrs_changed = !IsListEmpty(&copy->xattrs);
    copy->prop_compression_changed = copy->prop_compression != PropCompression_None;
    copy->inode_item_changed = true;

    for (le = copy->xattrs.Flink; le != &copy->xattrs; le = le->Flink) {
        CONTAINING_RECORD(le, xattr, list_entry)->dirty = true;
    }

    if (copy->type == BTRFS_FT_DIR) {
        copy->inode_item.size = 0;
        copy->hash_ptrs = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 256, ALLOC_TAG);
        copy->hash_ptrs_uc = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 256, ALLOC_TAG);

        if (!copy->hash_ptrs || !copy->hash_ptrs_uc) {
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlZeroMemory(copy->hash_ptrs, sizeof(LIST_ENTRY*) * 256);
        RtlZeroMemory(copy->hash_ptrs_uc, sizeof(LIST_ENTRY*) * 256);
    }

    acquire_fcb_lock_exclusive(Vcb);
    add_fcb_to_subvol(copy);
    InsertTailList(&Vcb->all_fcbs, &copy->list_entry_all);
    copy->subvol->fcbs_version++;
    release_fcb_lock(Vcb);

    Status = share_extents(fcb, copy);
    if (!NT_SUCCESS(Status))
        goto end;

    mark_fcb_dirty(copy);

    seq = next_seq(t);
    _snprintf(text, sizeof(text), "%08x", seq);

    Status = add_name(dir, copy, text, &fr);
    if (!NT_SUCCESS(Status))
        goto end;

    copy = NULL; // the name owns it now

    Status = add_note(t, seq, NOTE_SAVED, &path, NULL);
    if (NT_SUCCESS(Status))
        fcb->txn_id = fcb->txn_saved = t->id;

end:
    ExReleaseResourceLite(fcb->Header.Resource);
    ExFreePool(path.Buffer);

    if (copy) {
        copy->deleted = true;
        free_fcb(copy);
    }

    if (fr)
        free_fileref(fr);

    return Status;
}

// For the entry of every request that changes a file through a handle. Call it without locks.
// On success *pt is the transaction, or NULL: hand it to txf_after_change when the request is over.
NTSTATUS txf_before_change(PFILE_OBJECT FileObject, txn** pt) {
    NTSTATUS Status;
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;
    device_extension* Vcb;
    txn* t;

    *pt = NULL;

    if (!ccb || !fcb || ccb->NodeType != BTRFS_NODE_TYPE_CCB || !ccb->txn)
        return STATUS_SUCCESS;

    t = ccb->txn;

    if (!ccb->fileref)
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    if (!txf_enter(t))
        return STATUS_TRANSACTION_NOT_ACTIVE;

    Vcb = fcb->Vcb;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    Status = txf_save(t, ccb->fileref);
    ExReleaseResourceLite(&Vcb->tree_lock);

    if (!NT_SUCCESS(Status)) {
        txf_leave(t);
        return Status;
    }

    // The handle can be closed before the request is over.
    InterlockedIncrement(&t->refcount);
    *pt = t;

    return STATUS_SUCCESS;
}

void txf_after_change(txn* t) {
    if (t) {
        txf_leave(t);
        txf_release(t);
    }
}

static txn* find_by_id(uint64_t id) {
    LIST_ENTRY* le;
    txn* found = NULL;

    if (id == 0)
        return NULL;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->id == id) {
            InterlockedIncrement(&t->refcount);
            found = t;
            break;
        }
    }

    ExReleaseResourceLite(&txf_lock);

    return found;
}

// The running transaction that asked for the delete of this file, if any. Release it with txf_release.
txn* txf_of_delete(file_ref* fileref) {
    return find_by_id(fileref->txn_id);
}

// True if another running transaction has changed this file. NTFS refuses a second writer too.
bool txf_conflict(fcb* fcb, txn* t) {
    txn* other;

    if (fcb->txn_id == 0 || (t && t->id == fcb->txn_id))
        return false;

    other = find_by_id(fcb->txn_id);
    if (!other) {
        fcb->txn_id = 0;
        return false;
    }

    txf_release(other);

    return true;
}

static NTSTATUS start_rm(void);
static NTSTATUS NTAPI txf_notify(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg);

// The transaction this open belongs to, or NULL. Joins it at the first open. Call it without locks.
NTSTATUS txf_open(device_extension* Vcb, PFILE_OBJECT FileObject, txn** pt) {
    NTSTATUS Status;
    PTXN_PARAMETER_BLOCK block = IoGetTransactionParameterBlock(FileObject);
    LIST_ENTRY* le;
    txn* t;
    HANDLE transaction;
    OBJECT_ATTRIBUTES oa;
    LARGE_INTEGER time;

    *pt = NULL;

    if (!block || !block->TransactionObject)
        return STATUS_SUCCESS;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->object == block->TransactionObject && t->Vcb == Vcb) {
            InterlockedIncrement(&t->refcount);
            *pt = t;
            Status = STATUS_SUCCESS;
            goto end;
        }
    }

    Status = start_rm();
    if (!NT_SUCCESS(Status))
        goto end;

    t = ExAllocatePoolWithTag(NonPagedPool, sizeof(txn), ALLOC_TAG);
    if (!t) {
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    RtlZeroMemory(t, sizeof(txn));
    t->Vcb = Vcb;
    t->refcount = 2; // the list and the caller
    ExInitializeRundownProtection(&t->rundown);
    KeInitializeMutex(&t->mutex, 0);
    InitializeListHead(&t->ccbs);

    // Folders left by a power cut have older numbers.
    KeQuerySystemTime(&time);
    t->id = max((uint64_t)time.QuadPart, Vcb->txn_last + 1);
    Vcb->txn_last = t->id;

    Status = ObOpenObjectByPointer(block->TransactionObject, OBJ_KERNEL_HANDLE, NULL, TRANSACTION_ENLIST, *TmTransactionObjectType,
                                   KernelMode, &transaction);
    if (!NT_SUCCESS(Status)) {
        ExFreePool(t);
        goto end;
    }

    InitializeObjectAttributes(&oa, NULL, OBJ_KERNEL_HANDLE, NULL, NULL);

    Status = ZwCreateEnlistment(&t->enlistment, ENLISTMENT_ALL_ACCESS, txf_rm, transaction, &oa, 0,
                                TRANSACTION_NOTIFY_PREPREPARE | TRANSACTION_NOTIFY_PREPARE | TRANSACTION_NOTIFY_COMMIT | TRANSACTION_NOTIFY_ROLLBACK, t);
    ZwClose(transaction);

    if (!NT_SUCCESS(Status)) {
        ExFreePool(t);
        goto end;
    }

    ObReferenceObject(block->TransactionObject);
    t->object = block->TransactionObject;

    InsertTailList(&txf_list, &t->list_entry);
    t->listed = true;
    *pt = t;

end:
    ExReleaseResourceLite(&txf_lock);

    return Status;
}

// The same without joining: for code that runs under locks. Release it with txf_release.
txn* txf_find(device_extension* Vcb, PFILE_OBJECT FileObject) {
    PTXN_PARAMETER_BLOCK block = IoGetTransactionParameterBlock(FileObject);
    LIST_ENTRY* le;
    txn* found = NULL;

    if (!block || !block->TransactionObject)
        return NULL;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->object == block->TransactionObject && t->Vcb == Vcb) {
            InterlockedIncrement(&t->refcount);
            found = t;
            break;
        }
    }

    ExReleaseResourceLite(&txf_lock);

    return found;
}

// Ties a new handle to its transaction. Takes over the caller's reference.
void txf_bind(txn* t, ccb* ccb) {
    ExAcquireResourceExclusiveLite(&txf_lock, true);
    ccb->txn = t;
    InsertTailList(&t->ccbs, &ccb->txn_entry);
    ExReleaseResourceLite(&txf_lock);
}

void txf_unbind(ccb* ccb) {
    txn* t = ccb->txn;

    if (!t)
        return;

    ExAcquireResourceExclusiveLite(&txf_lock, true);
    RemoveEntryList(&ccb->txn_entry);
    ccb->txn = NULL;
    ExReleaseResourceLite(&txf_lock);

    txf_release(t);
}

static NTSTATUS remove_name(file_ref* fr) {
    NTSTATUS Status;
    LIST_ENTRY rollback;
    bool open = fr->open_count > 0;

    InitializeListHead(&rollback);

    if (open) {
        fr->delete_on_close = true;
        fr->posix_delete = true;
    }

    Status = delete_fileref(fr, open, NULL, &rollback);

    if (NT_SUCCESS(Status))
        clear_rollback(&rollback);
    else
        do_rollback(fr->fcb->Vcb, &rollback);

    return Status;
}

static NTSTATUS undo_created(device_extension* Vcb, root* subvol, txf_note* note) {
    NTSTATUS Status;
    file_ref* fr;

    Status = open_path(Vcb, subvol, note->paths, note->path_len, &fr);
    if (Status == STATUS_OBJECT_NAME_NOT_FOUND || Status == STATUS_OBJECT_PATH_NOT_FOUND)
        return STATUS_SUCCESS;
    else if (!NT_SUCCESS(Status))
        return Status;

    if (fr->fcb->type == BTRFS_FT_DIR && fr->fcb->inode_item.size != 0)
        Status = STATUS_DIRECTORY_NOT_EMPTY; // another program put files in it
    else
        Status = remove_name(fr);

    free_fileref(fr);

    return Status;
}

static NTSTATUS undo_moved(device_extension* Vcb, root* subvol, txf_note* note) {
    NTSTATUS Status;
    file_ref *old_parent = NULL, *fr = NULL, *taken;
    char* old_path = note->paths + note->path_len;
    USHORT start = name_start(old_path, note->old_path_len);
    ANSI_STRING utf8;
    UNICODE_STRING name;
    ULONG chars;

    name.Buffer = NULL;

    Status = open_path(Vcb, subvol, note->paths, note->path_len, &fr);
    if (!NT_SUCCESS(Status))
        goto end;

    Status = open_path(Vcb, subvol, old_path, start > 0 ? start - 1 : 0, &old_parent);
    if (!NT_SUCCESS(Status))
        goto end;

    if (old_parent->fcb->type != BTRFS_FT_DIR) {
        Status = STATUS_OBJECT_PATH_NOT_FOUND;
        goto end;
    }

    utf8.Buffer = old_path + start;
    utf8.Length = utf8.MaximumLength = note->old_path_len - start;

    Status = open_child(Vcb, old_parent, utf8.Buffer, utf8.Length, &taken);
    if (NT_SUCCESS(Status)) {
        // Another program took the name. The file stays where it is, and nothing is deleted.
        free_fileref(taken);
        Status = STATUS_OBJECT_NAME_COLLISION;
        goto end;
    } else if (Status != STATUS_OBJECT_NAME_NOT_FOUND)
        goto end;

    Status = utf8_to_utf16(NULL, 0, &chars, utf8.Buffer, utf8.Length);
    if (!NT_SUCCESS(Status))
        goto end;

    name.Buffer = ExAllocatePoolWithTag(PagedPool, chars + sizeof(WCHAR), ALLOC_TAG);
    if (!name.Buffer) {
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    utf8_to_utf16(name.Buffer, chars, &chars, utf8.Buffer, utf8.Length);
    name.Length = name.MaximumLength = (USHORT)chars;

    ExAcquireResourceExclusiveLite(fr->fcb->Header.Resource, true);

    if (old_parent == fr->parent)
        Status = rename_in_same_directory(fr, NULL, old_parent, &utf8, &name, NULL);
    else {
        Status = move_across_directories(fr, NULL, old_parent, &utf8, &name, NULL);

        if (NT_SUCCESS(Status))
            old_parent = NULL; // the file holds that reference now
    }

    ExReleaseResourceLite(fr->fcb->Header.Resource);

end:
    if (name.Buffer)
        ExFreePool(name.Buffer);

    if (fr)
        free_fileref(fr);

    if (old_parent)
        free_fileref(old_parent);

    return Status;
}

static void copy_string(ANSI_STRING* to, ANSI_STRING* from) {
    ANSI_STRING copy;

    copy.Buffer = NULL;
    copy.Length = copy.MaximumLength = 0;

    if (from->Buffer && from->Length > 0) {
        copy.Buffer = ExAllocatePoolWithTag(PagedPool, from->Length, ALLOC_TAG);

        if (copy.Buffer) {
            RtlCopyMemory(copy.Buffer, from->Buffer, from->Length);
            copy.Length = copy.MaximumLength = from->Length;
        }
    }

    replace_string(to, &copy);
}

// Puts the properties of `saved` back on fcb. The caller holds both exclusively.
static void restore_properties(struct _fcb* fcb, struct _fcb* saved) {
    LIST_ENTRY* le;
    uint64_t size = fcb->inode_item.size, nbytes = fcb->inode_item.nbytes, generation = fcb->inode_item.generation;
    uint64_t sequence = fcb->inode_item.sequence;
    uint32_t nlink = fcb->inode_item.nlink;

    fcb->inode_item = saved->inode_item;
    fcb->inode_item.size = size;
    fcb->inode_item.nbytes = nbytes;
    fcb->inode_item.generation = generation;
    fcb->inode_item.nlink = nlink;
    fcb->inode_item.sequence = sequence + 1;
    fcb->inode_item.transid = fcb->Vcb->superblock.generation;
    fcb->inode_item_changed = true;

    fcb->atts = saved->atts;
    fcb->atts_changed = true;
    fcb->atts_deleted = false;

    if (saved->sd) {
        ULONG len = RtlLengthSecurityDescriptor(saved->sd);
        SECURITY_DESCRIPTOR* sd = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);

        if (sd) {
            RtlCopyMemory(sd, saved->sd, len);

            if (fcb->sd)
                ExFreePool(fcb->sd);

            fcb->sd = sd;
            fcb->sd_dirty = true;
            fcb->sd_deleted = false;
        }
    }

    copy_string(&fcb->ea_xattr, &saved->ea_xattr);
    fcb->ealen = saved->ealen;
    fcb->ea_changed = true;

    copy_string(&fcb->reparse_xattr, &saved->reparse_xattr);
    fcb->reparse_xattr_changed = true;

    if (fcb->prop_compression != saved->prop_compression) {
        fcb->prop_compression = saved->prop_compression;
        fcb->prop_compression_changed = true;
    }

    for (le = fcb->xattrs.Flink; le != &fcb->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        xa->valuelen = 0;
        xa->dirty = true;
    }

    for (le = saved->xattrs.Flink; le != &saved->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0) {
            xattr* xa2 = ExAllocatePoolWithTag(PagedPool, offsetof(xattr, data[0]) + xa->namelen + xa->valuelen, ALLOC_TAG);

            if (xa2) {
                xa2->namelen = xa->namelen;
                xa2->valuelen = xa->valuelen;
                xa2->dirty = true;
                RtlCopyMemory(xa2->data, xa->data, xa->namelen + xa->valuelen);
                InsertTailList(&fcb->xattrs, &xa2->list_entry);
            }
        }
    }

    fcb->xattrs_changed = true;
}

static void delete_xattr_note(fcb* dir, xattr* xa) {
    xa->valuelen = 0;
    xa->dirty = true;
    dir->xattrs_changed = true;
    mark_fcb_dirty(dir);
}

// Puts a changed file back as its copy in the undo folder has it. Takes its own locks.
// `xa` is the note: it goes in the same tree_lock hold as the change.
static NTSTATUS undo_saved(device_extension* Vcb, file_ref* dir, txf_note* note, uint32_t seq, xattr* xa) {
    NTSTATUS Status;
    file_ref *fr = NULL, *copy = NULL;
    fcb *fcb, *saved;
    char text[12];
    LIST_ENTRY rollback;
    IO_STATUS_BLOCK iosb;
    CC_FILE_SIZES sizes;
    PFILE_OBJECT cache_owner;
    LARGE_INTEGER offset;
    int64_t old_size = 0;
    bool file = false, shorter = false;

    InitializeListHead(&rollback);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    _snprintf(text, sizeof(text), "%08x", seq);

    Status = open_child(Vcb, dir, text, 8, &copy);
    if (!NT_SUCCESS(Status))
        goto unlock;

    Status = open_path(Vcb, dir->fcb->subvol, note->paths, note->path_len, &fr);

    if (NT_SUCCESS(Status) && fr->fcb->type != copy->fcb->type)
        Status = STATUS_OBJECT_NAME_NOT_FOUND;

unlock:
    ExReleaseResourceLite(&Vcb->fileref_lock);
    ExReleaseResourceLite(&Vcb->tree_lock);

    if (!NT_SUCCESS(Status))
        goto end;

    fcb = fr->fcb;
    saved = copy->fcb;
    file = fcb->type == BTRFS_FT_REG_FILE;

    // Whatever the cache still holds goes to the blocks that are dropped below.
    if (file && fcb->nonpaged->segment_object.DataSectionObject)
        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(&fcb->nonpaged->size_lock, true);
    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);
    ExAcquireResourceExclusiveLite(saved->Header.Resource, true);

    if (file) {
        old_size = max(fcb->Header.FileSize.QuadPart, fcb->Header.AllocationSize.QuadPart);

        Status = STATUS_SUCCESS;

        if (old_size > 0)
            Status = excise_extents(Vcb, fcb, 0, sector_align((uint64_t)old_size, Vcb->superblock.sectorsize), NULL, &rollback);

        if (NT_SUCCESS(Status))
            Status = share_extents(saved, fcb);

        if (!NT_SUCCESS(Status)) {
            do_rollback(Vcb, &rollback);
            ExReleaseResourceLite(saved->Header.Resource);
            ExReleaseResourceLite(fcb->Header.Resource);
            ExReleaseResourceLite(&fcb->nonpaged->size_lock);
            ExReleaseResourceLite(&Vcb->tree_lock);
            goto end;
        }

        clear_rollback(&rollback);

        shorter = saved->Header.FileSize.QuadPart < fcb->Header.FileSize.QuadPart;

        fcb->inode_item.size = saved->inode_item.size;
        fcb->inode_item.nbytes = saved->inode_item.nbytes;
        fcb->Header.AllocationSize = saved->Header.AllocationSize;
        fcb->Header.FileSize = saved->Header.FileSize;
        fcb->Header.ValidDataLength = saved->Header.ValidDataLength;
    }

    restore_properties(fcb, saved);
    mark_fcb_dirty(fcb);
    delete_xattr_note(dir->fcb, xa);

    sizes.AllocationSize = fcb->Header.AllocationSize;
    sizes.FileSize = fcb->Header.FileSize;
    sizes.ValidDataLength = fcb->Header.ValidDataLength;

    ExReleaseResourceLite(saved->Header.Resource);
    ExReleaseResourceLite(&Vcb->tree_lock);

    if (file && fcb->nonpaged->segment_object.DataSectionObject) {
        // Never with a length of 0: that waits for ever if the file is still mapped.
        for (offset.QuadPart = 0; offset.QuadPart < old_size; offset.QuadPart += 0x40000000) {
            CcPurgeCacheSection(&fcb->nonpaged->segment_object, &offset, (ULONG)min(old_size - offset.QuadPart, 0x40000000), false);
        }
    }

    ExReleaseResourceLite(fcb->Header.Resource);

    cache_owner = file ? CcGetFileObjectFromSectionPtrsRef(&fcb->nonpaged->segment_object) : NULL;

    if (cache_owner && (sizes.FileSize.QuadPart >= old_size || MmCanFileBeTruncated(&fcb->nonpaged->segment_object, &sizes.FileSize))) {
        try {
            CcSetFileSizes(cache_owner, &sizes);
        } except (EXCEPTION_EXECUTE_HANDLER) {
            ERR("CcSetFileSizes threw exception %08lx\n", GetExceptionCode());
        }
    }

    ExReleaseResourceLite(&fcb->nonpaged->size_lock);

    // The cache clears the rest of the last page of a file that got shorter, and writing
    // that page out moves the times. So it is written now, and the old times go back on after.
    if (cache_owner && shorter) {
        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

        ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
        ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);
        fcb->inode_item.atime = saved->inode_item.atime;
        fcb->inode_item.ctime = saved->inode_item.ctime;
        fcb->inode_item.mtime = saved->inode_item.mtime;
        fcb->inode_item_changed = true;
        mark_fcb_dirty(fcb);
        ExReleaseResourceLite(fcb->Header.Resource);
        ExReleaseResourceLite(&Vcb->tree_lock);
    }

    if (cache_owner)
        ObDereferenceObject(cache_owner);

    Status = STATUS_SUCCESS;

end:
    if (copy)
        free_fileref(copy);

    if (fr)
        free_fileref(fr);

    return Status;
}

typedef struct {
    uint32_t seq;
    xattr* xa;
} note_ref;

// Undoes every note of an undo folder, the last one first. Returns false if a step could not be undone.
static bool undo_notes(device_extension* Vcb, file_ref* dir) {
    LIST_ENTRY* le;
    ULONG count = 0, i;
    note_ref* notes;
    uint32_t seq;
    bool all = true;

    for (le = dir->fcb->xattrs.Flink; le != &dir->fcb->xattrs; le = le->Flink) {
        if (is_note(CONTAINING_RECORD(le, xattr, list_entry), &seq))
            count++;
    }

    if (count == 0)
        return true;

    notes = ExAllocatePoolWithTag(PagedPool, count * sizeof(note_ref), ALLOC_TAG);
    if (!notes)
        return false;

    i = 0;
    for (le = dir->fcb->xattrs.Flink; le != &dir->fcb->xattrs && i < count; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (is_note(xa, &seq)) {
            ULONG at = i++;

            // A running transaction has them in order already. After a power cut they come by hash.
            while (at > 0 && notes[at - 1].seq > seq) {
                notes[at] = notes[at - 1];
                at--;
            }

            notes[at].seq = seq;
            notes[at].xa = xa;
        }
    }

    while (i > 0) {
        NTSTATUS Status;
        xattr* xa = notes[--i].xa;
        txf_note* note = (txf_note*)(xa->data + xa->namelen);

        if (offsetof(txf_note, paths) + (ULONG)note->path_len + note->old_path_len > xa->valuelen) {
            all = false;
            continue;
        }

        if (note->type == NOTE_SAVED)
            Status = undo_saved(Vcb, dir, note, notes[i].seq, xa);
        else {
            ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
            ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

            if (note->type == NOTE_CREATED)
                Status = undo_created(Vcb, dir->fcb->subvol, note);
            else if (note->type == NOTE_MOVED)
                Status = undo_moved(Vcb, dir->fcb->subvol, note);
            else
                Status = STATUS_NOT_SUPPORTED;

            if (NT_SUCCESS(Status))
                delete_xattr_note(dir->fcb, xa);

            ExReleaseResourceLite(&Vcb->fileref_lock);
            ExReleaseResourceLite(&Vcb->tree_lock);
        }

        if (!NT_SUCCESS(Status)) {
            ERR("could not undo note %08x of type %u: %08lx\n", notes[i].seq, note->type, Status);
            all = false;
        }
    }

    ExFreePool(notes);

    return all;
}

// Ends an undo folder: confirms what it holds, or undoes it. Then deletes it.
static void finish_folder(device_extension* Vcb, file_ref* dir, bool commit) {
    LIST_ENTRY* le;
    bool done = false;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    for (le = dir->fcb->xattrs.Flink; le != &dir->fcb->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0 && xa->namelen == sizeof(NOTE_DONE) - 1 && RtlCompareMemory(xa->data, NOTE_DONE, xa->namelen) == xa->namelen)
            commit = true;
    }

    // From here on a power cut finishes the commit, even if only some of the kept files are gone.
    if (commit)
        add_xattr(dir->fcb, NOTE_DONE, "1", 1);

    ExReleaseResourceLite(&Vcb->tree_lock);

    if (!commit && !undo_notes(Vcb, dir))
        return; // what could not be undone stays, with its note

    while (!done) {
        NTSTATUS Status;
        file_ref* fr = NULL;
        dir_child* dc = NULL;

        ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
        ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

        ExAcquireResourceSharedLite(&dir->fcb->nonpaged->dir_children_lock, true);

        if (!IsListEmpty(&dir->fcb->dir_children_index))
            dc = CONTAINING_RECORD(dir->fcb->dir_children_index.Flink, dir_child, list_entry_index);

        ExReleaseResourceLite(&dir->fcb->nonpaged->dir_children_lock);

        if (dc) {
            Status = open_fileref_child(Vcb, dir, &dc->name, true, true, false, PagedPool, &fr, NULL);

            if (NT_SUCCESS(Status)) {
                Status = fr->deleted ? STATUS_INTERNAL_ERROR : remove_name(fr);
                free_fileref(fr);
            }
        } else {
            Status = remove_name(dir);
            done = true;
        }

        ExReleaseResourceLite(&Vcb->fileref_lock);
        ExReleaseResourceLite(&Vcb->tree_lock);

        if (!NT_SUCCESS(Status)) {
            ERR("could not empty an undo folder: %08lx\n", Status);
            break;
        }
    }
}

// Commit or rollback, as KTM tells us. Runs without locks.
static void txf_end(txn* t, bool commit) {
    device_extension* Vcb;
    LIST_ENTRY* le;
    ULONG count = 0, i = 0;
    file_ref** open = NULL;
    IO_STATUS_BLOCK iosb;
    bool changed;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    Vcb = t->Vcb;

    if (t->listed) {
        RemoveEntryList(&t->list_entry);
        t->listed = false;
    }

    for (le = t->ccbs.Flink; le != &t->ccbs; le = le->Flink) {
        count++;
    }

    if (count > 0 && Vcb)
        open = ExAllocatePoolWithTag(PagedPool, count * sizeof(file_ref*), ALLOC_TAG);

    if (open) {
        for (le = t->ccbs.Flink; le != &t->ccbs; le = le->Flink) {
            ccb* ccb = CONTAINING_RECORD(le, struct _ccb, txn_entry);

            if (ccb->fileref) {
                increase_fileref_refcount(ccb->fileref);
                open[i++] = ccb->fileref;
            }
        }
    }

    ExReleaseResourceLite(&txf_lock);

    // After this, every request through a handle of the transaction is refused.
    ExWaitForRundownProtectionRelease(&t->rundown);

    if (!Vcb)
        goto end;

    FsRtlEnterFileSystem();

    while (i > 0) {
        file_ref* fr = open[--i];

        if (commit) {
            if (fr->fcb->type == BTRFS_FT_REG_FILE && !fr->fcb->ads && fr->fcb->nonpaged->segment_object.DataSectionObject)
                CcFlushCache(&fr->fcb->nonpaged->segment_object, NULL, 0, &iosb);
        } else if (fr->txn_id == t->id) {
            fr->delete_on_close = false;
            fr->posix_delete = false;
        }

        free_fileref(fr);
    }

    changed = !!t->dir;

    if (t->dir) {
        finish_folder(Vcb, t->dir, commit);
        free_fileref(t->dir);
        t->dir = NULL;
    }

    // The commit counts once the disk has it. Until then a power cut undoes the transaction.
    if (commit && changed)
        do_flush(Vcb);

    FsRtlExitFileSystem();

#ifdef TXF_LOG
    {
        char text[120];

        _snprintf(text, sizeof(text) - 1, "\r\nTXF %s created %lu moved %lu saved %lu\r\n", commit ? "commit" : "rollback",
                  t->counts[NOTE_CREATED], t->counts[NOTE_MOVED], t->counts[NOTE_SAVED]);
        text[sizeof(text) - 1] = 0;
        txf_log(text);
    }
#endif

end:
    if (open)
        ExFreePool(open);
}

static NTSTATUS NTAPI txf_notify(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg) {
    NTSTATUS Status = STATUS_SUCCESS;
    txn* t = key;

    UNUSED(rm_context);
    UNUSED(len);
    UNUSED(arg);

    switch (what) {
        case TRANSACTION_NOTIFY_PREPREPARE:
            Status = TmPrePrepareComplete(enlistment, clock);
            break;

        case TRANSACTION_NOTIFY_PREPARE:
            Status = TmPrepareComplete(enlistment, clock);
            break;

        case TRANSACTION_NOTIFY_COMMIT:
            txf_end(t, true);
            Status = TmCommitComplete(enlistment, clock);
            txf_release(t);
            break;

        case TRANSACTION_NOTIFY_ROLLBACK:
            txf_end(t, false);
            Status = TmRollbackComplete(enlistment, clock);
            txf_release(t);
            break;
    }

    return Status;
}

// Registers the driver with KTM, at the first transaction. The caller holds txf_lock.
static NTSTATUS start_rm(void) {
    NTSTATUS Status;
    OBJECT_ATTRIBUTES oa;
    GUID guid;

    if (txf_rm_object)
        return STATUS_SUCCESS;

    InitializeObjectAttributes(&oa, NULL, OBJ_KERNEL_HANDLE, NULL, NULL);

    // "Volatile": KTM keeps no log for us. Our own notes on the disk decide after a power cut.
    if (!txf_tm) {
        Status = ZwCreateTransactionManager(&txf_tm, TRANSACTIONMANAGER_ALL_ACCESS, &oa, NULL, TRANSACTION_MANAGER_VOLATILE, 0);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwCreateTransactionManager returned %08lx\n", Status);
            return Status;
        }
    }

    if (!txf_rm) {
        Status = ExUuidCreate(&guid);
        if (!NT_SUCCESS(Status))
            return Status;

        Status = ZwCreateResourceManager(&txf_rm, RESOURCEMANAGER_ALL_ACCESS, txf_tm, &guid, &oa, RESOURCE_MANAGER_VOLATILE, NULL);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwCreateResourceManager returned %08lx\n", Status);
            return Status;
        }
    }

    Status = ObReferenceObjectByHandle(txf_rm, 0, *TmResourceManagerObjectType, KernelMode, &txf_rm_object, NULL);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = TmEnableCallbacks(txf_rm_object, txf_notify, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("TmEnableCallbacks returned %08lx\n", Status);
        ObDereferenceObject(txf_rm_object);
        txf_rm_object = NULL;
    }

    return Status;
}

// A volume goes away: its transactions end with it, and the next mount undoes them from the disk.
void txf_forget_volume(device_extension* Vcb) {
    LIST_ENTRY* le;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->Vcb == Vcb)
            t->Vcb = NULL;
    }

    ExReleaseResourceLite(&txf_lock);
}

// After a mount: ends the transactions that a power cut left open. Call it without locks.
void txf_recover(device_extension* Vcb) {
    LIST_ENTRY* le;
    bool found = false;

    if (Vcb->readonly)
        return;

    for (le = Vcb->roots.Flink; le != &Vcb->roots; le = le->Flink) {
        root* r = CONTAINING_RECORD(le, root, list_entry);
        file_ref *top = NULL, *all = NULL;
        NTSTATUS Status;
        uint64_t tried = 0;
        struct btrfs_key searchkey;
        traverse_ptr tp;

        if (r->id != BTRFS_FS_TREE_OBJECTID && (r->id < BTRFS_FIRST_FREE_OBJECTID || r->id > BTRFS_LAST_FREE_OBJECTID))
            continue;

        if (r->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY || r->dropped)
            continue;

        ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

        // One look in the index per subvolume: most have no undo folder.
        searchkey.objectid = SUBVOL_ROOT_INODE;
        searchkey.type = BTRFS_DIR_ITEM_KEY;
        searchkey.offset = calc_crc32c(0xfffffffe, (uint8_t*)UNDO_FOLDER, sizeof(UNDO_FOLDER) - 1);

        Status = find_item(Vcb, r, &tp, &searchkey, false, NULL);
        if (!NT_SUCCESS(Status) || keycmp(tp.item->key, searchkey)) {
            ExReleaseResourceLite(&Vcb->tree_lock);
            continue;
        }

        ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

        Status = open_fileref_by_inode(Vcb, r, SUBVOL_ROOT_INODE, &top, NULL);

        if (NT_SUCCESS(Status))
            Status = open_child(Vcb, top, UNDO_FOLDER, sizeof(UNDO_FOLDER) - 1, &all);

        ExReleaseResourceLite(&Vcb->fileref_lock);
        ExReleaseResourceLite(&Vcb->tree_lock);

        while (NT_SUCCESS(Status)) {
            file_ref* dir = NULL;
            dir_child* dc = NULL;
            LIST_ENTRY* le2;

            ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
            ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);
            ExAcquireResourceSharedLite(&all->fcb->nonpaged->dir_children_lock, true);

            // A folder that could not be undone stays, so look past the ones already tried.
            for (le2 = all->fcb->dir_children_index.Flink; le2 != &all->fcb->dir_children_index; le2 = le2->Flink) {
                dir_child* dc2 = CONTAINING_RECORD(le2, dir_child, list_entry_index);

                if (dc2->index > tried) {
                    dc = dc2;
                    break;
                }
            }

            ExReleaseResourceLite(&all->fcb->nonpaged->dir_children_lock);

            if (dc) {
                tried = dc->index;
                Status = open_fileref_child(Vcb, all, &dc->name, true, true, false, PagedPool, &dir, NULL);
            }

            ExReleaseResourceLite(&Vcb->fileref_lock);
            ExReleaseResourceLite(&Vcb->tree_lock);

            if (!dc)
                break;

            if (NT_SUCCESS(Status)) {
                if (dir->fcb->type == BTRFS_FT_DIR && !dir->deleted) {
                    finish_folder(Vcb, dir, false);
                    found = true;
#ifdef TXF_LOG
                    txf_log("\r\nTXF ended at the start\r\n");
#endif
                }

                free_fileref(dir);
            }

            Status = STATUS_SUCCESS;
        }

        if (all)
            free_fileref(all);

        if (top)
            free_fileref(top);
    }

    if (found)
        do_flush(Vcb);
}

// True for the undo folders and what they hold. Programs may not open them.
bool txf_is_private(file_ref* fileref) {
    static const WCHAR name[] = L"" UNDO_FOLDER;

    for (; fileref && fileref->parent; fileref = fileref->parent) {
        if (fileref->parent->fcb->inode == SUBVOL_ROOT_INODE && fileref->parent->fcb->subvol == fileref->fcb->subvol &&
            fileref->dc && fileref->dc->name.Length == sizeof(name) - sizeof(WCHAR) &&
            RtlCompareMemory(fileref->dc->name.Buffer, name, fileref->dc->name.Length) == fileref->dc->name.Length)
            return true;
    }

    return false;
}
