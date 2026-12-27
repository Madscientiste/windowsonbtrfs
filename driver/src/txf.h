// File transactions. See txf.c and docs/transactions.md.

#pragma once

typedef struct _txn {
    LIST_ENTRY list_entry;
    LONG refcount;
    struct _device_extension* Vcb; // NULL once the volume is gone
    void* object;                  // KTM's transaction
    HANDLE enlistment;
    EX_RUNDOWN_REF rundown;        // requests in flight; commit and rollback wait for them
    uint64_t id;
    KMUTEX mutex;                  // dir and its notes; nothing is taken inside
    struct _file_ref* dir;         // the undo folder, made at the first change
    LONG seq;
    LIST_ENTRY ccbs;               // open handles
    ULONG counts[4];
    bool listed;
} txn;

void txf_init(void);
NTSTATUS txf_open(struct _device_extension* Vcb, PFILE_OBJECT FileObject, txn** pt);
txn* txf_find(struct _device_extension* Vcb, PFILE_OBJECT FileObject);
txn* txf_of_delete(struct _file_ref* fileref);
void txf_release(txn* t);
void txf_bind(txn* t, struct _ccb* ccb);
void txf_unbind(struct _ccb* ccb);
bool txf_enter(txn* t);
void txf_leave(txn* t);
bool txf_conflict(struct _fcb* fcb, txn* t);
NTSTATUS txf_note_created(txn* t, struct _file_ref* fileref, bool new_file);
NTSTATUS txf_path(struct _file_ref* fileref, ANSI_STRING* path);
NTSTATUS txf_note_moved(txn* t, struct _file_ref* fileref, ANSI_STRING* old_path);
NTSTATUS txf_park(txn* t, struct _file_ref* fileref, PIRP Irp);
NTSTATUS txf_save(txn* t, struct _file_ref* fileref);
NTSTATUS txf_before_change(PFILE_OBJECT FileObject, txn** pt);
void txf_after_change(txn* t);
void txf_recover(struct _device_extension* Vcb);
void txf_forget_volume(struct _device_extension* Vcb);
bool txf_is_private(struct _file_ref* fileref);
