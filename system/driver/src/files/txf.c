// File transactions: a group of file changes that all happen, or none does.
// The design is in system/driver/transactions.md.
//
// Each change is made at once. Before it, a note that says how to undo it is made ready for the
// transaction's undo folder, \$Txf\NUMBER, where it is kept as an extended attribute. Deleted
// files are moved there, and changed files get a copy there that shares their data.

#include "btrfs_drv.h"
#include "disk/checksums/crc32c.h"

#define NOTE_PREFIX "trusted.txf."
#define NOTE_DONE "trusted.txf.done"     // on an undo folder: its transaction was committed
#define NOTE_FAILED "trusted.txf.failed" // on an undo folder: an undo step failed, so nothing more is tried
#define NOTE_OURS "trusted.txf.ours"     // on \$Txf: the driver made it
#define UNDO_FOLDER "$Txf"
#define SUBVOL_ROOT_INODE 0x100

enum { NOTE_CREATED = 1, NOTE_MOVED = 2, NOTE_SAVED = 3 };

// A note names a file by its inode number, and a name by the inode number of its folder. These
// numbers stay the same when the file or a folder above it moves, and a transaction stays in one
// subvolume. An undo step only runs if the number at that name is still the one in the note.
#pragma pack(push, 1)
typedef struct {
    uint8_t type;
    uint64_t inode;        // the file
    uint64_t dir;          // the folder its name is in. Saved: the undo folder, for the name of the copy
    uint64_t old_dir;      // moved: the folder its name was in
    uint16_t name_len;
    uint16_t old_name_len;
    char names[1];         // the name, then the old name (moved only)
} note_data;
#pragma pack(pop)

// mingw's headers lack this part of KTM's interface for drivers.
typedef struct _KENLISTMENT* PKENLISTMENT;
typedef NTSTATUS (NTAPI *PTM_RM_NOTIFICATION)(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg);
NTSYSAPI NTSTATUS NTAPI TmEnableCallbacks(PVOID rm, PTM_RM_NOTIFICATION callback, PVOID rm_context);
NTSYSAPI NTSTATUS NTAPI TmPrePrepareComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmPrepareComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmCommitComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmRollbackComplete(PKENLISTMENT enlistment, PLARGE_INTEGER clock);
NTSYSAPI NTSTATUS NTAPI TmRollbackEnlistment(PKENLISTMENT enlistment, PLARGE_INTEGER clock);

static ERESOURCE txf_lock;      // the list of transactions and their handles; nothing is taken inside
static ERESOURCE txf_join_lock; // one thread at a time joins a transaction; KTM is called inside, never from KTM
static LIST_ENTRY txf_list;
static KMUTEX txf_folder_mutex; // one thread at a time looks for \$Txf and makes it, or a folder in it
static HANDLE txf_tm, txf_rm;
static void* txf_rm_object;

static const WCHAR undo_folder_name[] = L"" UNDO_FOLDER;

// The files that a transaction changed, by number. The mark on a file's object in memory
// (fcb->txn_id) is lost when the periodic save frees an object that nobody has open. So the
// transaction keeps the numbers itself, and txf_loaded puts the mark back. txf_lock guards the table.
typedef struct _file_mark {
    uint64_t inode; // 0: free
    bool saved;     // the undo folder has a copy of the file
} file_mark;

static LONG txf_marking; // transactions that have a table. With none, txf_loaded is one read.

// The entry in Windows' system event log for a rollback that stopped: event 1000 of the source "btrfs".
#define EVENT_ROLLBACK_STOPPED ((NTSTATUS)0xC00403E8)

#ifdef TXF_TEST
void txf_log(const char* text) {
    static KSPIN_LOCK lock; // zero means free
    KIRQL irql;

    // Two threads at once would mix their lines, and the tests count lines.
    KeAcquireSpinLock(&lock, &irql);

    for (const char* c = text; *c; c++) {
        for (unsigned int i = 0; i < 10000 && !(__inbyte(0x3fd) & 0x20); i++) { }
        __outbyte(0x3f8, *c);
    }

    KeReleaseSpinLock(&lock, irql);
}
#endif

void txf_init(void) {
    ExInitializeResourceLite(&txf_lock);
    ExInitializeResourceLite(&txf_join_lock);
    KeInitializeMutex(&txf_folder_mutex, 0);
    InitializeListHead(&txf_list);
}

static void txf_free(txn* t) {
    if (t->enlistment)
        ZwClose(t->enlistment);

    if (t->object)
        ObDereferenceObject(t->object);

    if (t->done)
        ExFreePool(t->done);

    if (t->stopped)
        ExFreePool(t->stopped);

    if (t->marks) {
        ExFreePool(t->marks);
        InterlockedDecrement(&txf_marking);
    }

    ExFreePool(t);
}

void txf_release(txn* t) {
    if (t && InterlockedDecrement(&t->refcount) == 0)
        txf_free(t);
}

bool txf_enter(txn* t) {
    return !t->failed && ExAcquireRundownProtection(&t->rundown);
}

void txf_leave(txn* t) {
    ExReleaseRundownProtection(&t->rundown);
}

// A change of the transaction went wrong half way, or can't be made. From here on its requests
// are refused, and so is its commit: KTM then rolls it back.
void txf_fail(txn* t) {
    if (InterlockedExchange(&t->failed, 1) == 0)
        ERR("transaction %I64x can't be committed any more\n", t->id);
}

// The place of a file in the table, or the free place where it would go. At most half is in use.
static file_mark* find_mark(file_mark* marks, ULONG size, uint64_t inode) {
    ULONG i = calc_crc32c(0xffffffff, (uint8_t*)&inode, sizeof(inode)) & (size - 1);

    while (marks[i].inode != 0 && marks[i].inode != inode) {
        i = (i + 1) & (size - 1);
    }

    return &marks[i];
}

// Makes room for one more file, before its change. The mark after the change then can't fail.
// The table is for one subvolume, as the undo folder is: a file of another one is refused here.
static NTSTATUS reserve_mark(txn* t, root* subvol) {
    NTSTATUS Status = STATUS_SUCCESS;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    if (!t->listed)
        Status = STATUS_TRANSACTION_NOT_ACTIVE;
    else if (t->mark_count + t->mark_spare > 0 && t->subvol != subvol->id)
        Status = STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;
    else if ((t->mark_count + t->mark_spare + 1) * 2 > t->mark_size) {
        ULONG size = t->mark_size ? t->mark_size * 2 : 64;
        file_mark* marks = ExAllocatePoolWithTag(PagedPool, size * sizeof(file_mark), ALLOC_TAG);

        if (!marks)
            Status = STATUS_INSUFFICIENT_RESOURCES;
        else {
            RtlZeroMemory(marks, size * sizeof(file_mark));

            for (ULONG i = 0; i < t->mark_size; i++) {
                if (t->marks[i].inode != 0)
                    *find_mark(marks, size, t->marks[i].inode) = t->marks[i];
            }

            if (t->marks)
                ExFreePool(t->marks);
            else
                InterlockedIncrement(&txf_marking);

            t->marks = marks;
            t->mark_size = size;
        }
    }

    if (NT_SUCCESS(Status)) {
        t->mark_spare++;
        t->subvol = subvol->id;
    }

    ExReleaseResourceLite(&txf_lock);

    return Status;
}

static void unreserve_mark(txn* t) {
    ExAcquireResourceExclusiveLite(&txf_lock, true);
    t->mark_spare--;
    ExReleaseResourceLite(&txf_lock);
}

// Marks a file as changed by t, in the room that reserve_mark made. Other programs and other
// transactions are kept off the file until t has ended. `saved`: the undo folder has a copy.
static void set_mark(txn* t, fcb* fcb, bool saved) {
    file_mark* m;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    m = find_mark(t->marks, t->mark_size, fcb->inode);

    if (m->inode == 0) {
        m->inode = fcb->inode;
        t->mark_count++;
    }

    m->saved = m->saved || saved;
    t->mark_spare--;

    ExReleaseResourceLite(&txf_lock);

    fcb->txn_id = t->id;

    if (saved)
        fcb->txn_saved = t->id;
}

// Marks a file that t is about to change without a note. The caller holds the file's lock.
NTSTATUS txf_mark(txn* t, fcb* fcb) {
    NTSTATUS Status = reserve_mark(t, fcb->subvol);

    if (NT_SUCCESS(Status))
        set_mark(t, fcb, false);

    return Status;
}

// A file was read from the disk. If a running transaction changed it earlier, its marks go back on.
// open_fcb calls this with the fcb lock held, before another thread can find the file.
void txf_loaded(fcb* fcb) {
    LIST_ENTRY* le;
    bool found = false;

    if (txf_marking == 0)
        return;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->Vcb == fcb->Vcb && t->marks && t->subvol == fcb->subvol->id) {
            file_mark* m = find_mark(t->marks, t->mark_size, fcb->inode);

            if (m->inode != 0) {
                fcb->txn_id = t->id;

                if (m->saved)
                    fcb->txn_saved = t->id;

                found = true;
                break;
            }
        }
    }

    ExReleaseResourceLite(&txf_lock);

    if (found) {
        TXF_LOG("\r\nTXF mark put back on file %I64x\r\n", fcb->inode);
    }
}

// The caller holds txf_lock exclusively. From here on the files of t are open to everyone again.
static void unlist(txn* t) {
    if (t->listed) {
        RemoveEntryList(&t->list_entry);
        t->listed = false;
    }

    if (t->marks) {
        ExFreePool(t->marks);
        t->marks = NULL;
        t->mark_size = 0;
        InterlockedDecrement(&txf_marking);
    }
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

// Gives fcb a name in parent. The name owns fcb from here on, also when this fails.
// The caller holds tree_lock.
static NTSTATUS add_name(file_ref* parent, fcb* fcb, const char* text, file_ref** pfr) {
    NTSTATUS Status;
    ANSI_STRING utf8;
    UNICODE_STRING name;
    WCHAR buffer[32];
    dir_child* dc;
    file_ref* fr;

    ascii_to_names(text, &utf8, &name, buffer);

    fr = create_fileref(fcb->Vcb);
    if (!fr) {
        fcb->deleted = true;
        free_fcb(fcb);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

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

// Opens the file that has this exact name in parent. The caller holds tree_lock and fileref_lock.
static NTSTATUS open_child(device_extension* Vcb, file_ref* parent, char* utf8, USHORT len, file_ref** pfr) {
    NTSTATUS Status;
    UNICODE_STRING name;
    ULONG chars;

    // Only a folder has the tables that the search reads.
    if (parent->fcb->type != BTRFS_FT_DIR)
        return STATUS_OBJECT_PATH_NOT_FOUND;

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

// Opens a file by its number. The caller holds tree_lock and fileref_lock.
static NTSTATUS open_inode(device_extension* Vcb, root* subvol, uint64_t inode, file_ref** pfr) {
    NTSTATUS Status = open_fileref_by_inode(Vcb, subvol, inode, pfr, NULL);

    if (Status == STATUS_INVALID_PARAMETER) // what open_fcb says when no file has this number
        return STATUS_OBJECT_NAME_NOT_FOUND;

    if (NT_SUCCESS(Status) && (*pfr)->deleted) {
        free_fileref(*pfr);
        Status = STATUS_OBJECT_NAME_NOT_FOUND;
    }

    return Status;
}

static xattr* find_xattr(fcb* fcb, const char* name) {
    USHORT namelen = (USHORT)strlen(name);
    LIST_ENTRY* le;

    for (le = fcb->xattrs.Flink; le != &fcb->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0 && xa->namelen == namelen && RtlCompareMemory(xa->data, name, namelen) == namelen)
            return xa;
    }

    return NULL;
}

static xattr* new_xattr(const char* name, const void* value, USHORT valuelen) {
    USHORT namelen = (USHORT)strlen(name);
    xattr* xa = ExAllocatePoolWithTag(PagedPool, offsetof(xattr, data[0]) + namelen + valuelen, ALLOC_TAG);

    if (!xa)
        return NULL;

    xa->namelen = namelen;
    xa->valuelen = valuelen;
    xa->dirty = true;
    RtlCopyMemory(xa->data, name, namelen);

    if (value)
        RtlCopyMemory(xa->data + namelen, value, valuelen);
    else
        RtlZeroMemory(xa->data + namelen, valuelen);

    return xa;
}

static void put_xattr(fcb* fcb, xattr* xa) {
    InsertTailList(&fcb->xattrs, &xa->list_entry);
    fcb->xattrs_changed = true;
    mark_fcb_dirty(fcb);
}

static NTSTATUS add_mark(fcb* fcb, const char* name) {
    xattr* xa = new_xattr(name, "1", 1);

    if (!xa)
        return STATUS_INSUFFICIENT_RESOURCES;

    put_xattr(fcb, xa);

    return STATUS_SUCCESS;
}

// Access rules for the undo folders: the system and the administrators, and nothing from the folder above.
static NTSTATUS private_sd(fcb* fcb) {
    NTSTATUS Status;
    SECURITY_DESCRIPTOR abs;
    PSID system = SeExports->SeLocalSystemSid, admins = SeExports->SeAliasAdminsSid;
    ULONG acl_len = sizeof(ACL) + 2 * FIELD_OFFSET(ACCESS_ALLOWED_ACE, SidStart) + RtlLengthSid(system) + RtlLengthSid(admins);
    ULONG len = 0;
    ACL* acl;
    SECURITY_DESCRIPTOR_RELATIVE* sd = NULL;

    acl = ExAllocatePoolWithTag(PagedPool, acl_len, ALLOC_TAG);
    if (!acl)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = RtlCreateAcl(acl, acl_len, ACL_REVISION);

    if (NT_SUCCESS(Status))
        Status = RtlAddAccessAllowedAceEx(acl, ACL_REVISION, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE, FILE_ALL_ACCESS, system);

    if (NT_SUCCESS(Status))
        Status = RtlAddAccessAllowedAceEx(acl, ACL_REVISION, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE, FILE_ALL_ACCESS, admins);

    if (NT_SUCCESS(Status))
        Status = RtlCreateSecurityDescriptor(&abs, SECURITY_DESCRIPTOR_REVISION);

    if (NT_SUCCESS(Status))
        Status = RtlSetOwnerSecurityDescriptor(&abs, system, false);

    if (NT_SUCCESS(Status))
        Status = RtlSetGroupSecurityDescriptor(&abs, system, false);

    if (NT_SUCCESS(Status))
        Status = RtlSetDaclSecurityDescriptor(&abs, true, acl, false);

    if (NT_SUCCESS(Status)) {
        RtlAbsoluteToSelfRelativeSD(&abs, NULL, &len);

        sd = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
        Status = sd ? RtlAbsoluteToSelfRelativeSD(&abs, sd, &len) : STATUS_INSUFFICIENT_RESOURCES;
    }

    ExFreePool(acl);

    if (!NT_SUCCESS(Status)) {
        if (sd)
            ExFreePool(sd);

        return Status;
    }

    sd->Control |= SE_DACL_PROTECTED;

    if (fcb->sd)
        ExFreePool(fcb->sd);

    fcb->sd = (SECURITY_DESCRIPTOR*)sd;
    fcb->sd_linux = false;
    fcb->sd_dirty = true;
    fcb->sd_deleted = false;

    return STATUS_SUCCESS;
}

// Makes a folder that only the driver uses. The caller holds tree_lock and fileref_lock.
static NTSTATUS make_folder(device_extension* Vcb, file_ref* parent, const char* text, const char* mark, file_ref** pfr) {
    NTSTATUS Status;
    fcb* fcb;
    SECURITY_SUBJECT_CONTEXT subjcont;

    Status = capture_caller(&subjcont);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = create_directory_fcb(Vcb, parent->fcb->subvol, parent->fcb, &subjcont, &fcb);
    SeReleaseSubjectContext(&subjcont);

    if (!NT_SUCCESS(Status))
        return Status;

    fcb->atts = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    fcb->atts_changed = true;

    Status = private_sd(fcb);

    if (NT_SUCCESS(Status) && mark)
        Status = add_mark(fcb, mark);

    if (!NT_SUCCESS(Status)) {
        fcb->deleted = true;
        free_fcb(fcb);
        return Status;
    }

    return add_name(parent, fcb, text, pfr);
}

// Opens \$Txf of a subvolume, the folder that holds the undo folders. Only one that the driver made
// counts: a program could have made another one before this driver was there, and so can Linux.
// The caller holds tree_lock and fileref_lock.
static NTSTATUS open_all(device_extension* Vcb, root* subvol, bool make, file_ref** pall) {
    NTSTATUS Status;
    file_ref *top, *all = NULL;

    Status = open_fileref_by_inode(Vcb, subvol, SUBVOL_ROOT_INODE, &top, NULL);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = open_child(Vcb, top, UNDO_FOLDER, sizeof(UNDO_FOLDER) - 1, &all);

    if (Status == STATUS_OBJECT_NAME_NOT_FOUND && make)
        Status = make_folder(Vcb, top, UNDO_FOLDER, NOTE_OURS, &all);
    else if (NT_SUCCESS(Status)) {
        fcb* fcb = all->fcb;

        if (fcb->type != BTRFS_FT_DIR || fcb->subvol != subvol)
            Status = STATUS_ACCESS_DENIED;
        else if (!find_xattr(fcb, NOTE_OURS)) {
            // An empty folder holds nothing that could be run, so it is taken over.
            if (make && fcb->inode_item.size == 0 && !(fcb->atts & FILE_ATTRIBUTE_REPARSE_POINT)) {
                ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

                Status = private_sd(fcb);

                if (NT_SUCCESS(Status))
                    Status = add_mark(fcb, NOTE_OURS);

                ExReleaseResourceLite(fcb->Header.Resource);
            } else
                Status = STATUS_ACCESS_DENIED;
        }

        if (!NT_SUCCESS(Status)) {
            ERR("\\$Txf of subvolume %I64x is not the driver's own\n", subvol->id);
            free_fileref(all);
        }
    }

    free_fileref(top);

    if (NT_SUCCESS(Status))
        *pall = all;

    return Status;
}

// The undo folder of t. A transaction stays in one subvolume: a file can't be moved to another one.
// The caller holds tree_lock and fileref_lock.
static NTSTATUS undo_folder(txn* t, root* subvol, file_ref** pdir) {
    NTSTATUS Status = STATUS_SUCCESS;
    device_extension* Vcb = t->Vcb;
    file_ref *all = NULL, *old;
    char name[20];

    KeWaitForSingleObject(&t->mutex, Executive, KernelMode, false, NULL);

    if (!t->dir) {
        bool other;

        // A delete that waits for its handles has no note yet, but its file is in the table.
        ExAcquireResourceSharedLite(&txf_lock, true);
        other = t->mark_count + t->mark_spare > 0 && t->subvol != subvol->id;
        ExReleaseResourceLite(&txf_lock);

        if (other) {
            Status = STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;
            goto end;
        }

        // The callers hold fileref_lock shared, so two transactions can come here at once.
        KeWaitForSingleObject(&txf_folder_mutex, Executive, KernelMode, false, NULL);

        Status = open_all(Vcb, subvol, true, &all);

        if (NT_SUCCESS(Status)) {
            _snprintf(name, sizeof(name), "%016I64x", t->id);

            Status = open_child(Vcb, all, name, 16, &old);
            if (NT_SUCCESS(Status)) {
                free_fileref(old);
                Status = STATUS_OBJECT_NAME_COLLISION;
            } else if (Status == STATUS_OBJECT_NAME_NOT_FOUND)
                Status = make_folder(Vcb, all, name, NULL, &t->dir);
        }

        KeReleaseMutex(&txf_folder_mutex, false);

        if (!NT_SUCCESS(Status))
            goto end;
    }

    if (t->dir->fcb->subvol != subvol)
        Status = STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

end:
    if (all)
        free_fileref(all);

    *pdir = t->dir;

    KeReleaseMutex(&t->mutex, false);

    return Status;
}

static bool is_note(xattr* xa, uint32_t* seq) {
    static const USHORT prefix = sizeof(NOTE_PREFIX) - 1;
    uint32_t n = 0;

    if (xa->namelen != prefix + 8 || RtlCompareMemory(xa->data, NOTE_PREFIX, prefix) != prefix)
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

static bool good_name(const char* name, USHORT len) {
    if (len == 0 || len > 255)
        return false;

    for (USHORT i = 0; i < len; i++) {
        if (name[i] == '/' || name[i] == 0)
            return false;
    }

    return true;
}

// True if a note makes sense. A note that does not is never run.
static bool good_note(xattr* xa) {
    note_data* note = (note_data*)(xa->data + xa->namelen);

    if (xa->valuelen < offsetof(note_data, names) ||
        offsetof(note_data, names) + (ULONG)note->name_len + note->old_name_len != xa->valuelen)
        return false;

    // Never the top folder of the subvolume, and none of the numbers below it, which btrfs keeps for itself.
    if (note->inode <= SUBVOL_ROOT_INODE || note->dir < SUBVOL_ROOT_INODE || !good_name(note->names, note->name_len))
        return false;

    if (note->type == NOTE_MOVED)
        return note->old_dir >= SUBVOL_ROOT_INODE && good_name(note->names + note->name_len, note->old_name_len);

    return (note->type == NOTE_CREATED || note->type == NOTE_SAVED) && note->old_name_len == 0;
}

// Makes a note ready. It is put into the undo folder once its change is made: see put_note.
static xattr* new_note(uint8_t type, uint64_t inode, uint64_t dir, ANSI_STRING* name, uint64_t old_dir, ANSI_STRING* old_name) {
    USHORT len = (USHORT)(offsetof(note_data, names) + name->Length + (old_name ? old_name->Length : 0));
    xattr* xa = new_xattr(NOTE_PREFIX "00000000", NULL, len);
    note_data* note;

    if (!xa)
        return NULL;

    note = (note_data*)(xa->data + xa->namelen);
    note->type = type;
    note->inode = inode;
    note->dir = dir;
    note->old_dir = old_dir;
    note->name_len = name->Length;
    note->old_name_len = old_name ? old_name->Length : 0;
    RtlCopyMemory(note->names, name->Buffer, name->Length);

    if (old_name)
        RtlCopyMemory(note->names + name->Length, old_name->Buffer, old_name->Length);

    return xa;
}

// Puts a note into the undo folder: this can't fail. The notes are undone by number, the last one first.
// The caller holds tree_lock since before the change, so one save has both.
static void put_note(txn* t, xattr* xa) {
    static const USHORT prefix = sizeof(NOTE_PREFIX) - 1;
    note_data* note = (note_data*)(xa->data + xa->namelen);
    char text[12];

    KeWaitForSingleObject(&t->mutex, Executive, KernelMode, false, NULL);

    _snprintf(text, sizeof(text), "%08x", (uint32_t)InterlockedIncrement(&t->seq));
    RtlCopyMemory(xa->data + prefix, text, 8);

    put_xattr(t->dir->fcb, xa);
    t->counts[note->type]++;

    KeReleaseMutex(&t->mutex, false);
}

// A note is ready, or NULL: makes room for the mark of its file too.
static NTSTATUS plan(txn* t, root* subvol, xattr** pxa) {
    NTSTATUS Status;

    if (!*pxa)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = reserve_mark(t, subvol);

    if (!NT_SUCCESS(Status)) {
        ExFreePool(*pxa);
        *pxa = NULL;
    }

    return Status;
}

// For a new file, folder or hard link, before it is made: the name `name` in `parent`.
// The caller holds tree_lock and fileref_lock. Hand the note to txf_note or to txf_drop.
NTSTATUS txf_plan_created(txn* t, file_ref* parent, PUNICODE_STRING name, xattr** pxa) {
    NTSTATUS Status;
    file_ref* dir;
    ANSI_STRING utf8;
    ULONG len;

    *pxa = NULL;

    Status = undo_folder(t, parent->fcb->subvol, &dir);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = utf16_to_utf8(NULL, 0, &len, name->Buffer, name->Length);
    if (!NT_SUCCESS(Status))
        return Status;

    if (len == 0 || len > 255)
        return STATUS_OBJECT_NAME_INVALID;

    utf8.Buffer = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
    if (!utf8.Buffer)
        return STATUS_INSUFFICIENT_RESOURCES;

    utf16_to_utf8(utf8.Buffer, len, &len, name->Buffer, name->Length);
    utf8.Length = utf8.MaximumLength = (USHORT)len;

    *pxa = new_note(NOTE_CREATED, 0, parent->fcb->inode, &utf8, 0, NULL);

    ExFreePool(utf8.Buffer);

#ifdef TXF_TEST
    {
        // The only way for a test to see what a failed transaction does.
        static const WCHAR fail[] = L"txf-test-fail";
        UNICODE_STRING us;

        us.Buffer = (WCHAR*)fail;
        us.Length = us.MaximumLength = sizeof(fail) - sizeof(WCHAR);

        if (RtlEqualUnicodeString(name, &us, true))
            txf_fail(t);
    }
#endif

    return plan(t, parent->fcb->subvol, pxa);
}

static bool can_move(file_ref* fileref) {
    return !fileref->fcb->ads && fileref->parent && fileref->dc && fileref->parent->fcb->subvol == fileref->fcb->subvol;
}

// For a file that gets the name `name` in the folder `to`, before the move.
// The caller holds tree_lock and fileref_lock. Hand the note to txf_note or to txf_drop.
NTSTATUS txf_plan_moved(txn* t, file_ref* fileref, file_ref* to, PANSI_STRING name, xattr** pxa) {
    NTSTATUS Status;
    file_ref* dir;

    *pxa = NULL;

    if (!can_move(fileref) || to->fcb->subvol != fileref->fcb->subvol)
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    Status = undo_folder(t, fileref->fcb->subvol, &dir);
    if (!NT_SUCCESS(Status))
        return Status;

    *pxa = new_note(NOTE_MOVED, fileref->fcb->inode, to->fcb->inode, name, fileref->parent->fcb->inode, &fileref->dc->utf8);

    return plan(t, fileref->fcb->subvol, pxa);
}

// The change of a note was made. `fcb` is the file that was created or moved.
void txf_note(txn* t, xattr* xa, fcb* fcb, bool new_file) {
    ((note_data*)(xa->data + xa->namelen))->inode = fcb->inode;

    // A new file needs no copy of its old state.
    set_mark(t, fcb, new_file);
    put_note(t, xa);
}

void txf_drop(txn* t, xattr* xa) {
    if (xa) {
        unreserve_mark(t);
        ExFreePool(xa);
    }
}

// Says if a file could be moved into the undo folder of t. The caller holds fileref_lock.
NTSTATUS txf_can_park(txn* t, file_ref* fileref) {
    NTSTATUS Status = STATUS_SUCCESS;

    if (!can_move(fileref))
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    KeWaitForSingleObject(&t->mutex, Executive, KernelMode, false, NULL);

    if (t->dir && t->dir->fcb->subvol != fileref->fcb->subvol)
        Status = STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    KeReleaseMutex(&t->mutex, false);

    return Status;
}

// Takes a file away without deleting it: it moves into the undo folder.
// The caller holds tree_lock, and fileref_lock exclusively.
NTSTATUS txf_park(txn* t, file_ref* fileref, PIRP Irp) {
    NTSTATUS Status;
    file_ref* dir;
    char text[12];
    ANSI_STRING utf8;
    UNICODE_STRING name;
    WCHAR buffer[12];
    xattr* xa;

    if (!can_move(fileref))
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    Status = undo_folder(t, fileref->fcb->subvol, &dir);
    if (!NT_SUCCESS(Status))
        return Status;

    _snprintf(text, sizeof(text), "%08x", (uint32_t)InterlockedIncrement(&t->seq));
    ascii_to_names(text, &utf8, &name, buffer);

    xa = new_note(NOTE_MOVED, fileref->fcb->inode, dir->fcb->inode, &utf8, fileref->parent->fcb->inode, &fileref->dc->utf8);
    if (!xa)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = reserve_mark(t, fileref->fcb->subvol);
    if (!NT_SUCCESS(Status)) {
        ExFreePool(xa);
        return Status;
    }

    increase_fileref_refcount(dir);

    ExAcquireResourceExclusiveLite(fileref->fcb->Header.Resource, true);

    // Another transaction can have changed the file since the delete was asked.
    if (txf_conflict(fileref->fcb, t))
        Status = STATUS_TRANSACTIONAL_CONFLICT;
    else if (!link_fits(fileref->fcb, dir->fcb, &utf8, fileref, NULL))
        Status = STATUS_FILE_SYSTEM_LIMITATION;
    else
        Status = move_across_directories(fileref, NULL, dir, &utf8, &name, Irp);

    if (NT_SUCCESS(Status))
        set_mark(t, fileref->fcb, false);
    else
        unreserve_mark(t);

    ExReleaseResourceLite(fileref->fcb->Header.Resource);

    if (NT_SUCCESS(Status))
        put_note(t, xa);
    else {
        // Nobody knows how far the move got.
        txf_fail(t);
        free_fileref(dir);
        ExFreePool(xa);
    }

    return Status;
}

static txn* find_by_id(device_extension* Vcb, uint64_t id);

// The last step of a delete that was asked for inside a transaction: the file moves to the undo folder.
// When the transaction is over, the file stays: its delete was undone, or it came too late.
// The caller holds tree_lock, and fileref_lock exclusively.
void txf_delete(file_ref* fileref, PIRP Irp) {
    txn* t = find_by_id(fileref->fcb->Vcb, fileref->txn_id);

    if (t && txf_enter(t)) {
        // A delete that can't be made is a change that is missing at the commit.
        if (!NT_SUCCESS(txf_park(t, fileref, Irp)))
            txf_fail(t);

        txf_leave(t);
    }

    txf_release(t);

    fileref->delete_on_close = false;
    fileref->posix_delete = false;
    fileref->txn_id = 0;
}

// Gives to_fcb the data of from_fcb, without copying it: both then point at the same blocks.
// If this fails, to_fcb is as before, and the caller's do_rollback gives the blocks back.
static NTSTATUS share_extents(struct _fcb* from_fcb, struct _fcb* to_fcb, LIST_ENTRY* rollback) {
    NTSTATUS Status = STATUS_SUCCESS;
    device_extension* Vcb = from_fcb->Vcb;
    LIST_ENTRY added;
    LIST_ENTRY* le;

    InitializeListHead(&added);

    for (le = from_fcb->extents.Flink; le != &from_fcb->extents; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);
        extent* ext2;

        if (ext->ignore)
            continue;

        ext2 = ExAllocatePoolWithTag(PagedPool, offsetof(extent, extent_data) + ext->datalen, ALLOC_TAG);
        if (!ext2) {
            Status = STATUS_INSUFFICIENT_RESOURCES;
            break;
        }

        ext2->offset = ext->offset;
        ext2->datalen = ext->datalen;
        RtlCopyMemory(&ext2->extent_data, &ext->extent_data, ext->datalen);
        ext2->unique = false;
        ext2->ignore = false;
        ext2->inserted = true;
        ext2->ondisk = ext2->indexed = ext2->dead = ext2->csum_saved = false;
        ext2->changed.Flink = NULL;
        ext2->csum = NULL;

        InsertTailList(&added, &ext2->list_entry);

        if (ext->csum) {
            uint64_t bytes = ext->extent_data.compression == BTRFS_COMPRESS_NONE ? ext->extent_data.num_bytes : ext->extent_data.disk_num_bytes;
            ULONG len = (ULONG)((bytes >> Vcb->sector_shift) * Vcb->csum_size);

            ext2->csum = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
            if (!ext2->csum) {
                Status = STATUS_INSUFFICIENT_RESOURCES;
                break;
            }

            RtlCopyMemory(ext2->csum, ext->csum, len);
        }

        if ((ext->extent_data.type == BTRFS_FILE_EXTENT_REG || ext->extent_data.type == BTRFS_FILE_EXTENT_PREALLOC) &&
            ext->extent_data.disk_num_bytes != 0) {
            chunk* c = get_chunk_from_address(Vcb, ext->extent_data.disk_bytenr);

            if (!c) {
                Status = STATUS_INTERNAL_ERROR;
                break;
            }

            Status = update_changed_extent_ref(Vcb, c, ext->extent_data.disk_bytenr, ext->extent_data.disk_num_bytes, to_fcb->subvol->id,
                                               to_fcb->inode, ext->offset - ext->extent_data.offset, 1,
                                               to_fcb->inode_item.flags & BTRFS_INODE_NODATASUM, false, NULL, rollback);
            if (!NT_SUCCESS(Status))
                break;

            // The file must not write into these blocks in place any more.
            ext->unique = false;
        }
    }

    // The list is in the order of the offsets, and every search in it counts on that. The extents that
    // to_fcb no longer uses are still in it until the next save, so the new ones can't just go to its end.
    le = to_fcb->extents.Flink;

    while (!IsListEmpty(&added)) {
        extent* ext = CONTAINING_RECORD(RemoveHeadList(&added), extent, list_entry);

        if (NT_SUCCESS(Status)) {
            while (le != &to_fcb->extents && CONTAINING_RECORD(le, extent, list_entry)->offset < ext->offset) {
                le = le->Flink;
            }

            InsertTailList(le, &ext->list_entry); // before le
        } else {
            if (ext->csum)
                ExFreePool(ext->csum);

            ExFreePool(ext);
        }
    }

    if (!NT_SUCCESS(Status))
        return Status;

    to_fcb->extents_changed = true;
    to_fcb->rewrite_extents = true;
    to_fcb->no_log = true;

    return STATUS_SUCCESS;
}

// A file, or a symbolic link to a file: btrfs keeps the target of the link as the data.
static bool holds_data(fcb* fcb) {
    return fcb->type == BTRFS_FT_REG_FILE || fcb->type == BTRFS_FT_SYMLINK;
}

static void replace_string(ANSI_STRING* to, ANSI_STRING* from) {
    if (to->Buffer)
        ExFreePool(to->Buffer);

    *to = *from;
    from->Buffer = NULL;
    from->Length = from->MaximumLength = 0;
}

// Keeps a copy of a file before a transaction changes it for the first time.
// The caller holds tree_lock, at most a shared fileref_lock, and no lock of the file.
NTSTATUS txf_save(txn* t, file_ref* fileref) {
    NTSTATUS Status;
    fcb *fcb = fileref->fcb, *copy = NULL;
    file_ref *dir, *fr = NULL;
    device_extension* Vcb = fcb->Vcb;
    char text[12];
    ANSI_STRING utf8;
    UNICODE_STRING name;
    WCHAR buffer[12];
    xattr* xa;
    LIST_ENTRY* le;
    LIST_ENTRY rollback;
    IO_STATUS_BLOCK iosb;

    if (fcb->txn_saved == t->id)
        return STATUS_SUCCESS;

    if (fcb->ads || fcb == Vcb->volume_fcb || fcb == Vcb->dummy_fcb || fcb->Header.Flags2 & FSRTL_FLAG2_IS_PAGING_FILE ||
        fcb->inode == SUBVOL_ROOT_INODE || (!holds_data(fcb) && fcb->type != BTRFS_FT_DIR))
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    ExAcquireResourceSharedLite(&Vcb->fileref_lock, true);
    Status = undo_folder(t, fcb->subvol, &dir);
    ExReleaseResourceLite(&Vcb->fileref_lock);

    if (!NT_SUCCESS(Status))
        return Status;

    _snprintf(text, sizeof(text), "%08x", (uint32_t)InterlockedIncrement(&t->seq));
    ascii_to_names(text, &utf8, &name, buffer);

    xa = new_note(NOTE_SAVED, fcb->inode, dir->fcb->inode, &utf8, 0, NULL);
    if (!xa)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = reserve_mark(t, fcb->subvol);
    if (!NT_SUCCESS(Status)) {
        ExFreePool(xa);
        return Status;
    }

    InitializeListHead(&rollback);

    // What other programs wrote before us belongs to the old state.
    if (fcb->type == BTRFS_FT_REG_FILE && fcb->nonpaged->segment_object.DataSectionObject)
        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

    ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

    if (fcb->txn_saved == t->id) {
        Status = STATUS_SUCCESS;
        goto end;
    }

    // Two transactions can have the file open since before either changed it. The first change wins.
    if (txf_conflict(fcb, t)) {
        Status = STATUS_TRANSACTIONAL_CONFLICT;
        goto end;
    }

    Status = duplicate_fcb(fcb, &copy);
    if (!NT_SUCCESS(Status)) {
        copy = NULL;
        goto end;
    }

    // The copy gets the checksums that the file has in memory. Without this, the first program to
    // open the copy would look for them on the disk, where a new file has none before the next save.
    copy->csum_loaded = fcb->csum_loaded;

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
    copy->sd_linux = fcb->sd_linux;
    copy->sd_dirty = copy->sd && !copy->sd_linux;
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
        copy->hash_ptrs = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 512, ALLOC_TAG);
        copy->hash_ptrs_uc = ExAllocatePoolWithTag(PagedPool, sizeof(LIST_ENTRY*) * 256, ALLOC_TAG);

        if (!copy->hash_ptrs || !copy->hash_ptrs_uc) {
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlZeroMemory(copy->hash_ptrs, sizeof(LIST_ENTRY*) * 512);
        RtlZeroMemory(copy->hash_ptrs_uc, sizeof(LIST_ENTRY*) * 256);
    }

    acquire_fcb_lock_exclusive(Vcb);
    add_fcb_to_subvol(copy);
    InsertTailList(&Vcb->all_fcbs, &copy->list_entry_all);
    copy->subvol->fcbs_version++;
    release_fcb_lock(Vcb);

    Status = share_extents(fcb, copy, &rollback);
    if (!NT_SUCCESS(Status))
        goto end;

    mark_fcb_dirty(copy);

    Status = add_name(dir, copy, text, &fr);
    copy = NULL; // the name owns it, and has freed it if it could not be made

    if (!NT_SUCCESS(Status))
        goto end;

    put_note(t, xa);
    xa = NULL;

    set_mark(t, fcb, true);

end:
    if (NT_SUCCESS(Status))
        clear_rollback(&rollback);
    else
        do_rollback(Vcb, &rollback);

    ExReleaseResourceLite(fcb->Header.Resource);

    if (xa) {
        unreserve_mark(t);
        ExFreePool(xa);
    }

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

    if (!ccb || !fcb || ccb->NodeType != BTRFS_NODE_TYPE_CCB)
        return STATUS_SUCCESS;

    // A rollback would take the change of this other program away with it.
    if (!ccb->txn)
        return fcb->txn_id != 0 && txf_conflict(fcb, NULL) ? STATUS_TRANSACTIONAL_CONFLICT : STATUS_SUCCESS;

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

// The running transaction with this number, or of this KTM object on this volume.
// Release it with txf_release.
static txn* find(device_extension* Vcb, uint64_t id, void* object) {
    LIST_ENTRY* le;
    txn* found = NULL;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->Vcb == Vcb && (object ? t->object == object : t->id == id)) {
            InterlockedIncrement(&t->refcount);
            found = t;
            break;
        }
    }

    ExReleaseResourceLite(&txf_lock);

    return found;
}

static txn* find_by_id(device_extension* Vcb, uint64_t id) {
    return id == 0 ? NULL : find(Vcb, id, NULL);
}

// True if another running transaction has changed this file. NTFS refuses a second writer too.
bool txf_conflict(fcb* fcb, txn* t) {
    uint64_t id = fcb->txn_id;
    txn* other;

    if (id == 0 || (t && t->id == id))
        return false;

    other = find_by_id(fcb->Vcb, id);
    if (!other) {
        // That transaction is over. A newer one may have put its own number in meanwhile.
        InterlockedCompareExchange64((LONG64*)&fcb->txn_id, 0, (LONG64)id);
        return false;
    }

    txf_release(other);

    return true;
}

// True if a program outside the transaction has the file open for writing.
// NTFS refuses a writer inside a transaction then, too.
// `FileObject` is the open that asks: the file's count of writers has it already.
bool txf_other_writers(txn* t, fcb* fcb, PFILE_OBJECT FileObject) {
    LIST_ENTRY* le;
    ULONG own = FileObject->WriteAccess ? 1 : 0;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = t->ccbs.Flink; le != &t->ccbs; le = le->Flink) {
        ccb* ccb = CONTAINING_RECORD(le, struct _ccb, txn_entry);

        if (ccb->txn_writer && ccb->fileref && ccb->fileref->fcb == fcb)
            own++;
    }

    ExReleaseResourceLite(&txf_lock);

    return fcb->share_access.Writers > own;
}

// True if a file has more streams than its data. An overwrite deletes them, and that can't be undone.
bool txf_has_streams(fcb* fcb) {
    bool found = false;

    if (fcb->type == BTRFS_FT_DIR || fcb->ads)
        return false;

    ExAcquireResourceSharedLite(&fcb->nonpaged->dir_children_lock, true);

    if (!IsListEmpty(&fcb->dir_children_index))
        found = CONTAINING_RECORD(fcb->dir_children_index.Flink, dir_child, list_entry_index)->index == 0;

    ExReleaseResourceLite(&fcb->nonpaged->dir_children_lock);

    return found;
}

static NTSTATUS start_rm(void);
static NTSTATUS NTAPI txf_notify(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg);

// Joins a transaction of KTM. The caller holds txf_join_lock, and not txf_lock: KTM's own locks
// are taken here, and KTM calls txf_notify with them, which takes txf_lock.
static NTSTATUS join(device_extension* Vcb, void* object, txn** pt) {
    NTSTATUS Status;
    txn* t;
    HANDLE transaction;
    OBJECT_ATTRIBUTES oa;
    LARGE_INTEGER time;
    bool ended;

    Status = start_rm();
    if (!NT_SUCCESS(Status))
        return Status;

    t = ExAllocatePoolWithTag(NonPagedPool, sizeof(txn), ALLOC_TAG);
    if (!t)
        return STATUS_INSUFFICIENT_RESOURCES;

    RtlZeroMemory(t, sizeof(txn));

    // A rollback that stops must be able to say so, also when memory is short by then.
    t->stopped = new_xattr(NOTE_FAILED, "1", 1);
    if (!t->stopped) {
        ExFreePool(t);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    t->Vcb = Vcb;
    t->refcount = 2; // KTM, until it says how the transaction ended, and the caller
    ExInitializeRundownProtection(&t->rundown);
    KeInitializeMutex(&t->mutex, 0);
    InitializeListHead(&t->ccbs);

    // Folders left by a power cut have older numbers.
    KeQuerySystemTime(&time);
    t->id = max((uint64_t)time.QuadPart, Vcb->txn_last + 1);
    Vcb->txn_last = t->id;

    Status = ObOpenObjectByPointer(object, OBJ_KERNEL_HANDLE, NULL, TRANSACTION_ENLIST, *TmTransactionObjectType, KernelMode, &transaction);
    if (!NT_SUCCESS(Status)) {
        txf_free(t);
        return Status;
    }

    ObReferenceObject(object);
    t->object = object;

    InitializeObjectAttributes(&oa, NULL, OBJ_KERNEL_HANDLE, NULL, NULL);

    // The transaction counts as an open file from here on. The caller holds a count of its own, so
    // the volume is not on its way out. txf_finish gives the count back: KTM can call it at once.
    InterlockedIncrement(&Vcb->open_files);
    t->held = true;

    Status = ZwCreateEnlistment(&t->enlistment, ENLISTMENT_ALL_ACCESS, txf_rm, transaction, &oa, 0,
                                TRANSACTION_NOTIFY_PREPREPARE | TRANSACTION_NOTIFY_PREPARE | TRANSACTION_NOTIFY_COMMIT | TRANSACTION_NOTIFY_ROLLBACK, t);
    ZwClose(transaction);

    if (!NT_SUCCESS(Status)) {
        InterlockedDecrement(&Vcb->open_files);
        t->enlistment = NULL;
        txf_free(t);
        return Status;
    }

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    // KTM may have ended the transaction already.
    ended = t->ended;

    if (!ended) {
        InsertTailList(&txf_list, &t->list_entry);
        t->listed = true;
    }

    ExReleaseResourceLite(&txf_lock);

    if (ended) {
        txf_release(t);
        return STATUS_TRANSACTION_NOT_ACTIVE;
    }

    *pt = t;

    return STATUS_SUCCESS;
}

// Counts as one open file of the volume: nothing frees the volume before txf_drop_volume. False if
// the volume is going away. `removing` is only set with tree_lock held, and whoever sets it looks
// at the count after that.
static bool hold_volume(device_extension* Vcb) {
    bool ok;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    ok = !Vcb->removing;

    if (ok)
        InterlockedIncrement(&Vcb->open_files);

    ExReleaseResourceLite(&Vcb->tree_lock);

    return ok;
}

// Gives back a count on the volume. As when the last handle closes, this frees a volume that was
// removed in the meantime. Call it without locks.
void txf_drop_volume(device_extension* Vcb) {
    // Once the count is given back, another close can free the volume. This keeps Vcb itself until we have looked.
    PDEVICE_OBJECT devobj = Vcb->devobj;
    LONG left;

    ObReferenceObject(devobj);
    left = InterlockedDecrement(&Vcb->open_files);

    if (left == 0 && Vcb->removing)
        uninit(Vcb);
    else if (Vcb->removing)
        TXF_LOG("\r\nTXF volume kept: %ld files open\r\n", left);

    ObDereferenceObject(devobj);
}

// The transaction this open belongs to, or NULL. Joins it at the first open. Call it without locks.
// `held`: the caller must call txf_drop_volume when its open is over.
NTSTATUS txf_open(device_extension* Vcb, PFILE_OBJECT FileObject, txn** pt, bool* held) {
    NTSTATUS Status = STATUS_SUCCESS;
    PTXN_PARAMETER_BLOCK block = IoGetTransactionParameterBlock(FileObject);

    *pt = NULL;
    *held = false;

    if (!block || !block->TransactionObject)
        return STATUS_SUCCESS;

    *pt = find(Vcb, 0, block->TransactionObject);
    if (*pt)
        return STATUS_SUCCESS;

    if (!hold_volume(Vcb))
        return STATUS_ACCESS_DENIED;

    *held = true;

    ExAcquireResourceExclusiveLite(&txf_join_lock, true);

    *pt = find(Vcb, 0, block->TransactionObject);
    if (!*pt)
        Status = join(Vcb, block->TransactionObject, pt);

    ExReleaseResourceLite(&txf_join_lock);

    return Status;
}

// The same without joining: for code that runs under locks. Release it with txf_release.
txn* txf_find(device_extension* Vcb, PFILE_OBJECT FileObject) {
    PTXN_PARAMETER_BLOCK block = IoGetTransactionParameterBlock(FileObject);

    if (!block || !block->TransactionObject)
        return NULL;

    return find(Vcb, 0, block->TransactionObject);
}

// Ties a new handle to its transaction. Takes over the caller's reference.
void txf_bind(txn* t, ccb* ccb, PFILE_OBJECT FileObject) {
    ExAcquireResourceExclusiveLite(&txf_lock, true);
    ccb->txn = t;
    ccb->txn_writer = FileObject->WriteAccess;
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

// A program closes a handle of a transaction. What the cache still holds of its writes goes to
// the disk now: the commit only sees the handles that are still open. Call it without locks.
void txf_cleanup(PFILE_OBJECT FileObject) {
    ccb* ccb = FileObject->FsContext2;
    fcb* fcb = FileObject->FsContext;
    txn* t = ccb && ccb->NodeType == BTRFS_NODE_TYPE_CCB ? ccb->txn : NULL;
    IO_STATUS_BLOCK iosb;

    if (!t)
        return;

    ccb->txn_writer = false;
    ccb->txn_closed = true;

    if (!FileObject->WriteAccess || fcb->type != BTRFS_FT_REG_FILE || fcb->ads || fcb->deleted ||
        !FileObject->SectionObjectPointer || !FileObject->SectionObjectPointer->DataSectionObject)
        return;

    if (!txf_enter(t))
        return;

    CcFlushCache(FileObject->SectionObjectPointer, NULL, 0, &iosb);

    if (!NT_SUCCESS(iosb.Status)) {
        ERR("CcFlushCache returned %08lx\n", iosb.Status);
        txf_fail(t);
    }

    txf_leave(t);
}

// True if no other handle of this handle's transaction still has the file open under this name.
// A delete that the transaction asked for waits for that: until then it can be taken back.
// The caller holds the file's lock, as every cleanup does.
bool txf_last_handle(ccb* ccb) {
    LIST_ENTRY* le;
    bool last = true;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = ccb->txn->ccbs.Flink; le != &ccb->txn->ccbs; le = le->Flink) {
        struct _ccb* other = CONTAINING_RECORD(le, struct _ccb, txn_entry);

        if (other != ccb && !other->txn_closed && other->fileref == ccb->fileref) {
            last = false;
            break;
        }
    }

    ExReleaseResourceLite(&txf_lock);

    return last;
}

// For a request that changes a file in a way that no note can undo: refused inside a transaction,
// and for another program on a file that a running transaction changed.
NTSTATUS txf_refuse(PFILE_OBJECT FileObject) {
    ccb* ccb = FileObject ? FileObject->FsContext2 : NULL;
    fcb* fcb = FileObject ? FileObject->FsContext : NULL;

    if (!ccb || !fcb || ccb->NodeType != BTRFS_NODE_TYPE_CCB)
        return STATUS_SUCCESS;

    if (ccb->txn)
        return STATUS_OPERATION_NOT_SUPPORTED_IN_TRANSACTION;

    return fcb->txn_id != 0 && txf_conflict(fcb, NULL) ? STATUS_TRANSACTIONAL_CONFLICT : STATUS_SUCCESS;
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

#ifdef TXF_TEST
// The only way for a test to see a rollback stop: the undo of a new file of one of these names fails.
// The second kind fails like low memory. The third does so twice, and then works.
#define TEST_UNDO_FAIL "txf-test-undo-fail"
#define TEST_UNDO_NOMEM "txf-test-undo-nomem"
#define TEST_UNDO_RETRY "txf-test-undo-retry"

static ULONG test_retries;

static bool test_name(note_data* note, const char* name) {
    return note->name_len == strlen(name) && RtlCompareMemory(note->names, name, note->name_len) == note->name_len;
}
#endif

// Deletes what a transaction created. The name may be gone, or belong to another file by now:
// then nothing of the transaction is left there.
static NTSTATUS undo_created(device_extension* Vcb, root* subvol, note_data* note) {
    NTSTATUS Status;
    file_ref *parent, *fr;

#ifdef TXF_TEST
    if (test_name(note, TEST_UNDO_FAIL))
        return STATUS_UNSUCCESSFUL;

    if (test_name(note, TEST_UNDO_NOMEM))
        return STATUS_INSUFFICIENT_RESOURCES;

    if (test_name(note, TEST_UNDO_RETRY)) {
        if (test_retries < 2) {
            test_retries++;
            return STATUS_INSUFFICIENT_RESOURCES;
        }

        test_retries = 0;
    }
#endif

    Status = open_inode(Vcb, subvol, note->dir, &parent);
    if (Status == STATUS_OBJECT_NAME_NOT_FOUND)
        return STATUS_SUCCESS;
    else if (!NT_SUCCESS(Status))
        return Status;

    Status = open_child(Vcb, parent, note->names, note->name_len, &fr);
    free_fileref(parent);

    if (Status == STATUS_OBJECT_NAME_NOT_FOUND || Status == STATUS_OBJECT_PATH_NOT_FOUND)
        return STATUS_SUCCESS;
    else if (!NT_SUCCESS(Status))
        return Status;

    // A folder that another program put files in stays, with those files.
    if (fr->fcb->inode != note->inode || fr->fcb->subvol != subvol || (fr->fcb->type == BTRFS_FT_DIR && fr->fcb->inode_item.size != 0))
        Status = STATUS_SUCCESS;
    else
        Status = remove_name(fr);

    free_fileref(fr);

    return Status;
}

// Gives a file its old name and folder back.
// *again is set to false once the move has begun: nobody knows how far a move that failed got.
static NTSTATUS undo_moved(device_extension* Vcb, root* subvol, note_data* note, bool* again) {
    NTSTATUS Status;
    file_ref *parent = NULL, *old_parent = NULL, *fr = NULL, *taken, *up;
    ANSI_STRING utf8;
    UNICODE_STRING name;
    ULONG chars;

    name.Buffer = NULL;

    Status = open_inode(Vcb, subvol, note->dir, &parent);
    if (!NT_SUCCESS(Status))
        goto end;

    Status = open_child(Vcb, parent, note->names, note->name_len, &fr);
    if (!NT_SUCCESS(Status))
        goto end;

    if (fr->fcb->inode != note->inode || fr->fcb->subvol != subvol) {
        Status = STATUS_OBJECT_NAME_NOT_FOUND; // another file has the name now
        goto end;
    }

    Status = open_inode(Vcb, subvol, note->old_dir, &old_parent);
    if (!NT_SUCCESS(Status))
        goto end;

    utf8.Buffer = note->names + note->name_len;
    utf8.Length = utf8.MaximumLength = note->old_name_len;

    Status = open_child(Vcb, old_parent, utf8.Buffer, utf8.Length, &taken);
    if (NT_SUCCESS(Status)) {
        // Another program took the name. The file stays where it is, and nothing is deleted.
        free_fileref(taken);
        Status = STATUS_OBJECT_NAME_COLLISION;
        goto end;
    } else if (Status != STATUS_OBJECT_NAME_NOT_FOUND)
        goto end;

    // Another program can have moved the old folder into this one: the way back would be a loop.
    for (up = old_parent; up; up = up->parent) {
        if (up->fcb == fr->fcb) {
            Status = STATUS_OBJECT_PATH_INVALID;
            goto end;
        }
    }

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

    // Other programs can have filled the place of the name. The file stays where it is then, too.
    if (!name_fits(old_parent->fcb, &utf8, old_parent == fr->parent ? fr->dc : NULL, NULL) || !link_fits(fr->fcb, old_parent->fcb, &utf8, fr, NULL)) {
        ExReleaseResourceLite(fr->fcb->Header.Resource);
        Status = STATUS_FILE_SYSTEM_LIMITATION;
        goto end;
    }

    *again = false;

    if (old_parent == fr->parent)
        Status = rename_in_same_directory(fr, NULL, old_parent, &utf8, &name, NULL);
    else {
        Status = move_across_directories(fr, NULL, old_parent, &utf8, &name, NULL);

        if (NT_SUCCESS(Status)) {
            old_parent = NULL; // the file holds that reference now

            if (fr->fcb->sd_linux)
                linux_rules_changed(fr->fcb);
        }
    }

    ExReleaseResourceLite(fr->fcb->Header.Resource);

end:
    if (name.Buffer)
        ExFreePool(name.Buffer);

    if (fr)
        free_fileref(fr);

    if (parent)
        free_fileref(parent);

    if (old_parent)
        free_fileref(old_parent);

    return Status;
}

typedef struct {
    SECURITY_DESCRIPTOR* sd;
    bool sd_linux;
    ANSI_STRING ea, reparse;
    LIST_ENTRY xattrs;
} kept_properties;

static void free_properties(kept_properties* p) {
    if (p->sd)
        ExFreePool(p->sd);

    if (p->ea.Buffer)
        ExFreePool(p->ea.Buffer);

    if (p->reparse.Buffer)
        ExFreePool(p->reparse.Buffer);

    while (!IsListEmpty(&p->xattrs)) {
        ExFreePool(CONTAINING_RECORD(RemoveHeadList(&p->xattrs), xattr, list_entry));
    }
}

static bool copy_string(ANSI_STRING* to, ANSI_STRING* from) {
    to->Buffer = NULL;
    to->Length = to->MaximumLength = 0;

    if (!from->Buffer || from->Length == 0)
        return true;

    to->Buffer = ExAllocatePoolWithTag(PagedPool, from->Length, ALLOC_TAG);
    if (!to->Buffer)
        return false;

    RtlCopyMemory(to->Buffer, from->Buffer, from->Length);
    to->Length = to->MaximumLength = from->Length;

    return true;
}

// Copies the properties of `saved`. All the memory a restore needs is taken here, before the
// first change to the file.
static NTSTATUS copy_properties(struct _fcb* saved, kept_properties* p) {
    LIST_ENTRY* le;

    RtlZeroMemory(p, sizeof(kept_properties));
    InitializeListHead(&p->xattrs);

    if (saved->sd) {
        ULONG len = RtlLengthSecurityDescriptor(saved->sd);

        p->sd = ExAllocatePoolWithTag(PagedPool, len, ALLOC_TAG);
        if (!p->sd)
            return STATUS_INSUFFICIENT_RESOURCES;

        RtlCopyMemory(p->sd, saved->sd, len);
        p->sd_linux = saved->sd_linux;
    }

    if (!copy_string(&p->ea, &saved->ea_xattr) || !copy_string(&p->reparse, &saved->reparse_xattr)) {
        free_properties(p);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    for (le = saved->xattrs.Flink; le != &saved->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0) {
            xattr* xa2 = ExAllocatePoolWithTag(PagedPool, offsetof(xattr, data[0]) + xa->namelen + xa->valuelen, ALLOC_TAG);

            if (!xa2) {
                free_properties(p);
                return STATUS_INSUFFICIENT_RESOURCES;
            }

            xa2->namelen = xa->namelen;
            xa2->valuelen = xa->valuelen;
            xa2->dirty = true;
            RtlCopyMemory(xa2->data, xa->data, xa->namelen + xa->valuelen);
            InsertTailList(&p->xattrs, &xa2->list_entry);
        }
    }

    return STATUS_SUCCESS;
}

// Puts the properties of `saved` back on fcb, from the copy `p`. The caller holds both exclusively.
static void restore_properties(struct _fcb* fcb, struct _fcb* saved, kept_properties* p) {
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

    if (p->sd) {
        if (fcb->sd)
            ExFreePool(fcb->sd);

        fcb->sd = p->sd;
        p->sd = NULL;
        fcb->sd_linux = p->sd_linux;
        fcb->sd_dirty = true;
        fcb->sd_deleted = p->sd_linux;
        linux_rules_changed(fcb);
    }

    replace_string(&fcb->ea_xattr, &p->ea);
    fcb->ealen = saved->ealen;
    fcb->ea_changed = true;

    replace_string(&fcb->reparse_xattr, &p->reparse);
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

    while (!IsListEmpty(&p->xattrs)) {
        InsertTailList(&fcb->xattrs, RemoveHeadList(&p->xattrs));
    }

    fcb->xattrs_changed = true;
}

static void delete_xattr_note(fcb* dir, xattr* xa) {
    xa->valuelen = 0;
    xa->dirty = true;
    dir->xattrs_changed = true;
    mark_fcb_dirty(dir);
}

#ifdef TXF_TEST
// Says so if a file that got its old blocks back has no checksums for them in memory.
static void check_csums(fcb* fcb) {
    LIST_ENTRY* le;

    if (fcb->inode_item.flags & BTRFS_INODE_NODATASUM)
        return;

    for (le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, list_entry);

        if (!ext->ignore && ext->extent_data.type == BTRFS_FILE_EXTENT_REG && !ext->csum) {
            TXF_LOG("\r\nTXF file %I64x restored without checksums\r\n", fcb->inode);
            return;
        }
    }
}

#define TXF_CHECK_CSUMS(fcb) check_csums(fcb)
#else
#define TXF_CHECK_CSUMS(fcb)
#endif

#ifndef SCAN_TRIES
#define SCAN_TRIES 300 // about 5 seconds, for all files of a transaction together
#endif

// Puts a changed file back as its copy in the undo folder has it. Takes its own locks.
// `xa` is the note: it goes in the same tree_lock hold as the change.
static NTSTATUS undo_saved(device_extension* Vcb, file_ref* dir, note_data* note, xattr* xa, ULONG* scan_tries) {
    NTSTATUS Status;
    file_ref *fr = NULL, *copy = NULL;
    fcb *fcb, *saved;
    LIST_ENTRY rollback;
    IO_STATUS_BLOCK iosb;
    CC_FILE_SIZES sizes;
    PFILE_OBJECT cache_owner;
    LARGE_INTEGER offset;
    kept_properties props;
    int64_t old_size = 0;
    bool file = false, shorter = false;

    InitializeListHead(&rollback);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    Status = note->dir == dir->fcb->inode ? open_child(Vcb, dir, note->names, note->name_len, &copy) : STATUS_OBJECT_NAME_NOT_FOUND;

    if (NT_SUCCESS(Status))
        Status = open_inode(Vcb, dir->fcb->subvol, note->inode, &fr);

    // The file itself can be in the undo folder: the transaction deleted it after this change.
    // A file can have become a symbolic link, or the other way round.
    if (NT_SUCCESS(Status) && (fr->fcb == copy->fcb || fr->fcb->ads ||
        (fr->fcb->type != copy->fcb->type && (!holds_data(fr->fcb) || !holds_data(copy->fcb)))))
        Status = STATUS_OBJECT_NAME_NOT_FOUND;

    ExReleaseResourceLite(&Vcb->fileref_lock);
    ExReleaseResourceLite(&Vcb->tree_lock);

    if (!NT_SUCCESS(Status))
        goto end;

    fcb = fr->fcb;
    saved = copy->fcb;
    file = holds_data(fcb);

    // Whatever the cache still holds goes to the blocks that are dropped below.
    if (file && fcb->nonpaged->segment_object.DataSectionObject)
        CcFlushCache(&fcb->nonpaged->segment_object, NULL, 0, &iosb);

    while (true) {
        LARGE_INTEGER wait;

        ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
        ExAcquireResourceExclusiveLite(&fcb->nonpaged->size_lock, true);
        ExAcquireResourceExclusiveLite(fcb->Header.Resource, true);

        // A virus scan would keep the cancelled content in memory, and only a refused request ends one. So wait.
        if (!file || *scan_tries == 0 ||
            scan_lets_go(fcb, 0, max(fcb->Header.FileSize.QuadPart, fcb->Header.AllocationSize.QuadPart)))
            break;

        ExReleaseResourceLite(fcb->Header.Resource);
        ExReleaseResourceLite(&fcb->nonpaged->size_lock);
        ExReleaseResourceLite(&Vcb->tree_lock);

        (*scan_tries)--;
        wait.QuadPart = -100000; // 10 ms
        KeDelayExecutionThread(KernelMode, false, &wait);
    }

    ExAcquireResourceExclusiveLite(saved->Header.Resource, true);

    Status = copy_properties(saved, &props);

    if (NT_SUCCESS(Status) && file) {
        old_size = max(fcb->Header.FileSize.QuadPart, fcb->Header.AllocationSize.QuadPart);
        Status = excise_extents(Vcb, fcb, 0, WHOLE_FILE, NULL, &rollback);

        // A copy that was read from the disk again has no checksums in memory yet. The file needs
        // them with its old blocks: its reads are checked, and nothing loads them later.
        if (NT_SUCCESS(Status))
            Status = fcb_load_csums(Vcb, saved, NULL);

        if (NT_SUCCESS(Status))
            Status = share_extents(saved, fcb, &rollback);

        if (NT_SUCCESS(Status)) {
            fcb->csum_loaded = true;
            TXF_CHECK_CSUMS(fcb);
        } else
            free_properties(&props);
    }

    if (!NT_SUCCESS(Status)) {
        do_rollback(Vcb, &rollback);
        ExReleaseResourceLite(saved->Header.Resource);
        ExReleaseResourceLite(fcb->Header.Resource);
        ExReleaseResourceLite(&fcb->nonpaged->size_lock);
        ExReleaseResourceLite(&Vcb->tree_lock);
        goto end;
    }

    if (file) {
        clear_rollback(&rollback);

        shorter = saved->Header.FileSize.QuadPart < fcb->Header.FileSize.QuadPart;

        fcb->inode_item.size = saved->inode_item.size;
        fcb->inode_item.nbytes = saved->inode_item.nbytes;
        fcb->Header.AllocationSize = saved->Header.AllocationSize;
        fcb->Header.FileSize = saved->Header.FileSize;
        fcb->Header.ValidDataLength = saved->Header.ValidDataLength;
    }

    restore_properties(fcb, saved, &props);

    if (fcb->type != saved->type) {
        fcb->type = saved->type;

        if (fr->dc) {
            fr->dc->type = fcb->type;
            mark_fileref_dirty(fr);
        }
    }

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
            if (!CcPurgeCacheSection(&fcb->nonpaged->segment_object, &offset, (ULONG)min(old_size - offset.QuadPart, 0x40000000), false) && fcb->scans)
                fcb->purge_to = max(fcb->purge_to, (uint64_t)old_size);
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

#define UNDO_TRIES 5

static void wait_for_memory(void) {
    LARGE_INTEGER wait;

    wait.QuadPart = -2000000; // 200 ms
    KeDelayExecutionThread(KernelMode, false, &wait);
}

// One undo step. *again says if a step that failed can be tried once more.
static NTSTATUS undo_note(device_extension* Vcb, file_ref* dir, xattr* xa, bool* again, ULONG* scan_tries) {
    NTSTATUS Status;
    note_data* note = (note_data*)(xa->data + xa->namelen);

    *again = true;

    if (!good_note(xa))
        return STATUS_INVALID_PARAMETER;

    if (note->type == NOTE_SAVED)
        return undo_saved(Vcb, dir, note, xa, scan_tries);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
    ExAcquireResourceExclusiveLite(&Vcb->fileref_lock, true);

    if (note->type == NOTE_CREATED)
        Status = undo_created(Vcb, dir->fcb->subvol, note);
    else
        Status = undo_moved(Vcb, dir->fcb->subvol, note, again);

    if (NT_SUCCESS(Status))
        delete_xattr_note(dir->fcb, xa);

    ExReleaseResourceLite(&Vcb->fileref_lock);
    ExReleaseResourceLite(&Vcb->tree_lock);

    return Status;
}

// Undoes the notes of an undo folder, the last one first. Stops at the first step that fails:
// the steps before it in time count on it. Returns what that step said.
static NTSTATUS undo_notes(device_extension* Vcb, file_ref* dir) {
    NTSTATUS Status = STATUS_SUCCESS;
    LIST_ENTRY* le;
    ULONG count = 0, i, tries, scan_tries = SCAN_TRIES;
    note_ref* notes = NULL;
    uint32_t seq;

    for (le = dir->fcb->xattrs.Flink; le != &dir->fcb->xattrs; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0 && is_note(xa, &seq))
            count++;
    }

    if (count == 0)
        return STATUS_SUCCESS;

    for (tries = 0; !notes && tries < UNDO_TRIES; tries++) {
        if (tries > 0)
            wait_for_memory();

        notes = ExAllocatePoolWithTag(PagedPool, count * sizeof(note_ref), ALLOC_TAG);
    }

    if (!notes)
        return STATUS_INSUFFICIENT_RESOURCES;

    i = 0;
    for (le = dir->fcb->xattrs.Flink; le != &dir->fcb->xattrs && i < count; le = le->Flink) {
        xattr* xa = CONTAINING_RECORD(le, xattr, list_entry);

        if (xa->valuelen > 0 && is_note(xa, &seq)) {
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

    while (i > 0 && NT_SUCCESS(Status)) {
        xattr* xa = notes[--i].xa;
        note_data* note = (note_data*)(xa->data + xa->namelen);
        bool again;

        // Low memory can pass, and a rollback that stops leaves the files half undone for good.
        for (tries = 1; ; tries++) {
            Status = undo_note(Vcb, dir, xa, &again, &scan_tries);

            if (Status != STATUS_INSUFFICIENT_RESOURCES || !again || tries == UNDO_TRIES)
                break;

            TXF_LOG("\r\nTXF undo tried again: note %08x\r\n", notes[i].seq);
            wait_for_memory();
        }

        if (!NT_SUCCESS(Status)) {
            ERR("could not undo note %08x: %08lx\n", notes[i].seq, Status);
            TXF_LOG("\r\nTXF undo failed: note %08x kind %u file %I64x: %08lx\r\n", notes[i].seq, note->type, note->inode, Status);
        }
    }

    ExFreePool(notes);

    return Status;
}

// Tells the administrator that an undo folder stays, in Windows' system event log.
static void log_stopped(device_extension* Vcb, file_ref* dir, NTSTATUS why) {
    static const WCHAR text[] = L": the rollback of a file transaction stopped";
    static const WCHAR prefix[] = L"\\" UNDO_FOLDER L"\\";
    USHORT name = dir->dc ? dir->dc->name.Length : 0;
    ULONG size = sizeof(IO_ERROR_LOG_PACKET) + sizeof(prefix) - sizeof(WCHAR) + name + sizeof(text);
    IO_ERROR_LOG_PACKET* entry;
    uint8_t* to;

    if (size > ERROR_LOG_MAXIMUM_SIZE)
        return;

    entry = IoAllocateErrorLogEntry(Vcb->devobj, (UCHAR)size);
    if (!entry)
        return;

    RtlZeroMemory(entry, size);
    entry->ErrorCode = EVENT_ROLLBACK_STOPPED;
    entry->FinalStatus = why;
    entry->NumberOfStrings = 1;
    entry->StringOffset = sizeof(IO_ERROR_LOG_PACKET);

    to = (uint8_t*)entry + entry->StringOffset;
    RtlCopyMemory(to, prefix, sizeof(prefix) - sizeof(WCHAR));
    to += sizeof(prefix) - sizeof(WCHAR);

    if (name > 0)
        RtlCopyMemory(to, dir->dc->name.Buffer, name);

    RtlCopyMemory(to + name, text, sizeof(text));

    IoWriteErrorLogEntry(entry);
}

// Ends an undo folder: confirms what it holds, or undoes it. Then deletes it.
// `done` is the mark of a commit, made ready by the caller, or NULL. `stopped` is the mark of a
// rollback that stops, made ready by the caller: without it nothing is undone. Both are used or freed.
// Returns false if the folder stays, because a step failed now or earlier.
static bool finish_folder(device_extension* Vcb, file_ref* dir, bool commit, xattr* done, xattr* stopped) {
    bool failed, ended = false;

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    failed = !!find_xattr(dir->fcb, NOTE_FAILED);

    // From here on a power cut finishes the commit, even if only some of the kept files are gone.
    if (find_xattr(dir->fcb, NOTE_DONE)) {
        commit = true;

        if (done)
            ExFreePool(done);
    } else if (done)
        put_xattr(dir->fcb, done);

    ExReleaseResourceLite(&Vcb->tree_lock);

    // A failed undo is not tried again: the files may have changed since.
    if (failed) {
        TXF_LOG("\r\nTXF failed folder left alone\r\n");

        if (stopped)
            ExFreePool(stopped);

        return false;
    }

    if (!commit) {
        NTSTATUS Status;

        if (!stopped)
            return false;

        Status = undo_notes(Vcb, dir);

        if (!NT_SUCCESS(Status)) {
            // Whatever the reason, low memory too: programs can change the files from now on,
            // and a later try would undo their work.
            ExAcquireResourceSharedLite(&Vcb->tree_lock, true);
            ExAcquireResourceExclusiveLite(dir->fcb->Header.Resource, true);
            put_xattr(dir->fcb, stopped);
            ExReleaseResourceLite(dir->fcb->Header.Resource);
            ExReleaseResourceLite(&Vcb->tree_lock);

            ERR("undo folder %I64x stays: not all of its transaction could be undone\n", dir->fcb->inode);
            log_stopped(Vcb, dir, Status);

            return false;
        }
    }

    if (stopped)
        ExFreePool(stopped);

    while (!ended) {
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
            ended = true;
        }

        ExReleaseResourceLite(&Vcb->fileref_lock);
        ExReleaseResourceLite(&Vcb->tree_lock);

        if (!NT_SUCCESS(Status)) {
            ERR("could not empty an undo folder: %08lx\n", Status);
            return false;
        }
    }

    return true;
}

// The files that the handles of t have open. Free each with free_fileref, and the list with ExFreePool.
// The caller holds txf_lock.
static file_ref** open_files(txn* t, ULONG* pcount) {
    LIST_ENTRY* le;
    ULONG count = 0, i = 0;
    file_ref** open;

    for (le = t->ccbs.Flink; le != &t->ccbs; le = le->Flink) {
        count++;
    }

    open = ExAllocatePoolWithTag(PagedPool, (count + 1) * sizeof(file_ref*), ALLOC_TAG);

    if (open) {
        for (le = t->ccbs.Flink; le != &t->ccbs; le = le->Flink) {
            ccb* ccb = CONTAINING_RECORD(le, struct _ccb, txn_entry);

            if (ccb->fileref) {
                increase_fileref_refcount(ccb->fileref);
                open[i++] = ccb->fileref;
            }
        }
    }

    *pcount = i;

    return open;
}

// The first half of a commit: no request of the transaction runs after this, and all it did is on
// the disk. Returns false if that can't be promised. Runs without locks.
static bool txf_prepare(txn* t) {
    device_extension* Vcb;
    file_ref** open;
    ULONG count;
    IO_STATUS_BLOCK iosb;
    bool ok;

    ExAcquireResourceExclusiveLite(&txf_lock, true);
    Vcb = t->Vcb;
    t->working = true;
    open = open_files(t, &count);
    ExReleaseResourceLite(&txf_lock);

    ExWaitForRundownProtectionRelease(&t->rundown);

#ifdef TXF_TEST
    {
        // For the log of a Windows update: what does its installer still have open at a commit?
        ULONG twice = 0;

        for (ULONG i = 1; open && i < count; i++) {
            for (ULONG j = 0; j < i; j++) {
                if (open[i] == open[j]) {
                    twice++;
                    break;
                }
            }
        }

        TXF_LOG("\r\nTXF prepare: %lu handles open, %lu on a file that has another\r\n", count, twice);
    }
#endif

    // Nothing is written to a volume that was dismounted. Read `removing` after `working` is set:
    // see txf_wait_ends.
    ok = open && Vcb && !t->failed && !Vcb->readonly && !Vcb->removing;

    FsRtlEnterFileSystem();

    while (open && count > 0) {
        file_ref* fr = open[--count];

        if (ok && fr->fcb->type == BTRFS_FT_REG_FILE && !fr->fcb->ads && !fr->deleted && !fr->fcb->deleted &&
            fr->fcb->nonpaged->segment_object.DataSectionObject) {
            CcFlushCache(&fr->fcb->nonpaged->segment_object, NULL, 0, &iosb);

            if (!NT_SUCCESS(iosb.Status)) {
                ERR("CcFlushCache returned %08lx\n", iosb.Status);
                ok = false;
            }
        }

        free_fileref(fr);
    }

    if (ok && t->dir) {
        if (!t->done)
            t->done = new_xattr(NOTE_DONE, "1", 1);

        ok = t->done && NT_SUCCESS(do_flush(Vcb));
    }

    FsRtlExitFileSystem();

    if (open)
        ExFreePool(open);

    ExAcquireResourceExclusiveLite(&txf_lock, true);
    t->working = false;
    ExReleaseResourceLite(&txf_lock);

    return ok;
}

// Commit or rollback, as KTM tells us. Runs without locks. Returns false if it ran before.
static bool txf_finish(txn* t, bool commit) {
    device_extension* Vcb;
    bool again, held, stuck = false;

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    // It stays in the list until the end is on the disk: its files are closed to everyone till then.
    Vcb = t->Vcb;
    again = t->ended;
    t->ended = true;

    if (!again)
        t->working = true;

    ExReleaseResourceLite(&txf_lock);

    if (again)
        return false;

    // After this, every request through a handle of the transaction is refused.
    ExWaitForRundownProtectionRelease(&t->rundown);

    if (Vcb && t->dir && Vcb->removing) {
        // The volume was dismounted or its disk removed, and nothing may be written to it any more.
        // The notes on the disk end the transaction at the next mount. Read `removing` after
        // `working` is set: see txf_wait_ends.
        FsRtlEnterFileSystem();
        free_fileref(t->dir);
        FsRtlExitFileSystem();
        t->dir = NULL;
        stuck = true;
        TXF_LOG("\r\nTXF end left to the next mount\r\n");
    } else if (Vcb && t->dir) {
        NTSTATUS Status;
        xattr* done = NULL;

        if (commit) {
            done = t->done ? t->done : new_xattr(NOTE_DONE, "1", 1);
            t->done = NULL;

            if (!done)
                ERR("out of memory: a power cut would undo this commit\n");
        }

        FsRtlEnterFileSystem();

        finish_folder(Vcb, t->dir, commit, done, t->stopped);
        t->stopped = NULL;
        free_fileref(t->dir);
        t->dir = NULL;

        // The end counts once the disk has it. Until then the next start would undo the transaction,
        // or undo it once more, with all that other programs did to its files in between.
        Status = do_flush(Vcb);

        if (!NT_SUCCESS(Status)) {
            ERR("do_flush returned %08lx: the files of transaction %I64x stay closed\n", Status, t->id);
            TXF_LOG("\r\nTXF end not saved: %08lx\r\n", Status);
            stuck = true;
        }

        FsRtlExitFileSystem();
    }

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    // A transaction whose end is not on the disk stays in the list, with a reference of its own,
    // until the volume goes away. Its files stay closed to everyone in the meantime.
    if (stuck) {
        t->stuck = true;
        InterlockedIncrement(&t->refcount);
    } else
        unlist(t);

    t->working = false;
    held = t->held;
    t->held = false;

    ExReleaseResourceLite(&txf_lock);

    TXF_LOG("\r\nTXF %s created %lu moved %lu saved %lu\r\n", commit ? "commit" : "rollback",
            t->counts[NOTE_CREATED], t->counts[NOTE_MOVED], t->counts[NOTE_SAVED]);

    // Last: this can free the volume.
    if (held) {
        FsRtlEnterFileSystem();
        txf_drop_volume(Vcb);
        FsRtlExitFileSystem();
    }

    return true;
}

static NTSTATUS NTAPI txf_notify(PKENLISTMENT enlistment, PVOID rm_context, PVOID key, ULONG what, PLARGE_INTEGER clock, ULONG len, PVOID arg) {
    NTSTATUS Status = STATUS_SUCCESS;
    txn* t = key;

    UNUSED(rm_context);
    UNUSED(len);
    UNUSED(arg);

    TXF_LOG("\r\nTXF notify %lx\r\n", what);

    switch (what) {
        case TRANSACTION_NOTIFY_PREPREPARE:
            Status = TmPrePrepareComplete(enlistment, clock);
            break;

        case TRANSACTION_NOTIFY_PREPARE:
            if (txf_prepare(t))
                Status = TmPrepareComplete(enlistment, clock);
            else {
                // We can't promise the commit. Our part is undone now, and KTM tells the others.
                txf_finish(t, false);
                Status = TmRollbackEnlistment(enlistment, clock);
            }

            break;

        case TRANSACTION_NOTIFY_COMMIT:
            txf_finish(t, true);
            Status = TmCommitComplete(enlistment, clock);
            txf_release(t);
            break;

        case TRANSACTION_NOTIFY_ROLLBACK:
            txf_finish(t, false);
            Status = TmRollbackComplete(enlistment, clock);
            txf_release(t);
            break;
    }

    return Status;
}

// Registers the driver with KTM, at the first transaction. The caller holds txf_join_lock.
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
    LIST_ENTRY stuck;

    InitializeListHead(&stuck);

    TXF_LOG("\r\nTXF volume freed\r\n");

    ExAcquireResourceExclusiveLite(&txf_lock, true);

    le = txf_list.Flink;

    while (le != &txf_list) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        le = le->Flink;

        if (t->Vcb == Vcb) {
            t->Vcb = NULL;
            t->held = false;

            if (t->stuck) {
                unlist(t);
                InsertTailList(&stuck, &t->list_entry);
            }
        }
    }

    ExReleaseResourceLite(&txf_lock);

    while (!IsListEmpty(&stuck)) {
        txf_release(CONTAINING_RECORD(RemoveHeadList(&stuck), txn, list_entry));
    }
}

// True if a commit or a rollback works on the volume right now (`working`), or if a transaction
// has changes that its rollback would take back (`changes`).
static bool in_use(device_extension* Vcb, bool changes) {
    LIST_ENTRY* le;
    bool found = false;

    ExAcquireResourceSharedLite(&txf_lock, true);

    for (le = txf_list.Flink; le != &txf_list; le = le->Flink) {
        txn* t = CONTAINING_RECORD(le, txn, list_entry);

        if (t->Vcb == Vcb && !t->stuck && (t->working || (changes && t->dir))) {
            found = true;
            break;
        }
    }

    ExReleaseResourceLite(&txf_lock);

    return found;
}

// A volume with a transaction that changed something can't be locked, as with an open file. The end
// of the transaction changes the volume and saves it, under the program that locked it.
bool txf_busy(device_extension* Vcb) {
    return in_use(Vcb, true);
}

// Waits until no commit and no rollback works on the volume. dismount_volume calls it once
// `removing` is set. An end that starts later sees `removing` and leaves the volume alone. So nothing
// is written after the dismount has returned. The last end may free the volume: Vcb is only compared.
void txf_wait_ends(device_extension* Vcb) {
    LARGE_INTEGER delay;

    delay.QuadPart = -100000; // 10 ms

    while (in_use(Vcb, false)) {
        KeDelayExecutionThread(KernelMode, false, &delay);
    }
}

// After a mount: ends the transactions that a power cut left open. mount_vol calls it with tree_lock
// held, before any program can open a file.
void txf_recover(device_extension* Vcb) {
    LIST_ENTRY* le;
    bool found = false;

    if (Vcb->readonly)
        return;

    for (le = Vcb->roots.Flink; le != &Vcb->roots; le = le->Flink) {
        root* r = CONTAINING_RECORD(le, root, list_entry);
        file_ref* all = NULL;
        NTSTATUS Status;
        uint64_t tried = 0;
        struct btrfs_key searchkey;
        traverse_ptr tp;

        if (r->id != BTRFS_FS_TREE_OBJECTID && (r->id < BTRFS_FIRST_FREE_OBJECTID || r->id > BTRFS_LAST_FREE_OBJECTID))
            continue;

        if (r->root_item.flags & BTRFS_ROOT_SUBVOL_RDONLY || r->dropped)
            continue;

        if (Vcb->readonly)
            break;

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

        // A \$Txf that the driver did not make is left alone, with all it holds.
        Status = open_all(Vcb, r, false, &all);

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
                if (dir->fcb->type == BTRFS_FT_DIR && dir->fcb->subvol == r && !dir->deleted) {
                    xattr* stopped = new_xattr(NOTE_FAILED, "1", 1);

                    if (!stopped) {
                        // Nothing may change before a start that has the memory to undo this.
                        ERR("out of memory: the volume is read-only until the next start\n");
                        Vcb->readonly = true;
                        free_fileref(dir);
                        break;
                    }

                    if (finish_folder(Vcb, dir, false, NULL, stopped)) {
                        TXF_LOG("\r\nTXF ended at the start\r\n");
                    }

                    found = true;
                }

                free_fileref(dir);
            }

            Status = STATUS_SUCCESS;
        }

        if (all)
            free_fileref(all);
    }

    if (found && !Vcb->readonly)
        do_flush(Vcb);
}

static bool is_undo_name(PUNICODE_STRING name, bool any_case) {
    UNICODE_STRING us;

    us.Buffer = (WCHAR*)undo_folder_name;
    us.Length = us.MaximumLength = sizeof(undo_folder_name) - sizeof(WCHAR);

    return RtlEqualUnicodeString(name, &us, any_case);
}

// True for the undo folders and what they hold. Programs may look, and no more.
// True for the folder \$Txf of a subvolume.
static bool is_all(file_ref* fileref) {
    return fileref->parent->fcb->inode == SUBVOL_ROOT_INODE && fileref->parent->fcb->subvol == fileref->fcb->subvol &&
           fileref->dc && is_undo_name(&fileref->dc->name, false);
}

bool txf_is_private(file_ref* fileref) {
    for (; fileref && fileref->parent; fileref = fileref->parent) {
        if (is_all(fileref))
            return true;
    }

    return false;
}

// True if this open may change or delete something in the undo folders: only what a rollback that
// stopped has left, and only for who may delete that undo folder, so the system and administrators.
bool txf_may_clear(file_ref* fileref, PIRP Irp) {
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    SECURITY_SUBJECT_CONTEXT* subject = &IrpSp->Parameters.Create.SecurityContext->AccessState->SubjectSecurityContext;
    file_ref *dir = NULL, *fr;
    ACCESS_MASK granted;
    NTSTATUS Status;
    bool ok;

    // The undo folder of one transaction is the folder right below \$Txf.
    for (fr = fileref; fr && fr->parent && !is_all(fr); fr = fr->parent) {
        dir = fr;
    }

    if (!fr || !fr->parent || !dir)
        return false;

    ExAcquireResourceSharedLite(dir->fcb->Header.Resource, true);

    ok = find_xattr(dir->fcb, NOTE_FAILED) && dir->fcb->sd;

    if (ok) {
        SeLockSubjectContext(subject);
        ok = SeAccessCheck(dir->fcb->sd, subject, true, DELETE, 0, NULL, IoGetFileObjectGenericMapping(), UserMode, &granted, &Status);
        SeUnlockSubjectContext(subject);
    }

    ExReleaseResourceLite(dir->fcb->Header.Resource);

    return ok;
}

// True if no program may add this name to this folder: the folder is an undo folder, or the
// name is the one of \$Txf itself, in any case of letters.
bool txf_reserved(file_ref* parent, PUNICODE_STRING name) {
    if (parent->fcb->inode == SUBVOL_ROOT_INODE && is_undo_name(name, true))
        return true;

    return txf_is_private(parent);
}

// True for \$Txf in the list of its folder: programs that copy or count a whole disk should not see it.
bool txf_hidden(file_ref* dir, dir_child* dc) {
    return dir->fcb->inode == SUBVOL_ROOT_INODE && is_undo_name(&dc->name, false);
}

// SPDX-License-Identifier: LGPL-3.0-or-later
