// File transactions. See txf.c and system/driver/transactions.md.

#pragma once

typedef struct _txn {
    LIST_ENTRY list_entry;
    LONG refcount;
    struct _device_extension* Vcb; // NULL once the volume is gone
    void* object;                  // KTM's transaction
    HANDLE enlistment;
    EX_RUNDOWN_REF rundown;        // requests in flight; commit and rollback wait for them
    uint64_t id;
    KMUTEX mutex;                  // dir and its notes; the locks of the undo folders are taken inside
    struct _file_ref* dir;         // the undo folder, made at the first change
    xattr* done;                   // the mark of a commit, ready before KTM is told that we can commit
    LONG seq;
    LONG failed;                   // a change went wrong half way: no more requests, and no commit
    LIST_ENTRY ccbs;               // open handles
    ULONG counts[4];
    bool listed;
    bool ended;
    bool stuck;                    // its end is not on the disk: it stays in the list
    bool held;                     // it counts as an open file of the volume, which so stays until the end is done
    bool working;                  // a commit or a rollback works on the volume right now
    xattr* stopped;                // the mark of a rollback that stopped, ready since the transaction began
    uint64_t subvol;               // the subvolume of the files below
    struct _file_mark* marks;       // the files that the transaction changed, by number: a hash table
    ULONG mark_size, mark_count, mark_spare;
} txn;

// A line on the serial port, for the tests.
#ifdef TXF_TEST
void txf_log(const char* text);
#define TXF_LOG(...) do { char line[120]; _snprintf(line, sizeof(line) - 1, __VA_ARGS__); line[sizeof(line) - 1] = 0; txf_log(line); } while (0)
#else
#define TXF_LOG(...)
#endif

void txf_init(void);
NTSTATUS txf_open(struct _device_extension* Vcb, PFILE_OBJECT FileObject, txn** pt, bool* held);
void txf_drop_volume(struct _device_extension* Vcb);
bool txf_busy(struct _device_extension* Vcb);
void txf_wait_ends(struct _device_extension* Vcb);
txn* txf_find(struct _device_extension* Vcb, PFILE_OBJECT FileObject);
void txf_release(txn* t);
void txf_bind(txn* t, struct _ccb* ccb, PFILE_OBJECT FileObject);
void txf_unbind(struct _ccb* ccb);
void txf_cleanup(PFILE_OBJECT FileObject);
bool txf_enter(txn* t);
void txf_leave(txn* t);
void txf_fail(txn* t);
bool txf_conflict(struct _fcb* fcb, txn* t);
bool txf_other_writers(txn* t, struct _fcb* fcb, PFILE_OBJECT FileObject);
bool txf_has_streams(struct _fcb* fcb);
NTSTATUS txf_plan_created(txn* t, struct _file_ref* parent, PUNICODE_STRING name, xattr** note);
NTSTATUS txf_plan_moved(txn* t, struct _file_ref* fileref, struct _file_ref* to, PANSI_STRING name, xattr** note);
void txf_note(txn* t, xattr* note, struct _fcb* fcb, bool new_file);
void txf_drop(txn* t, xattr* note);
NTSTATUS txf_mark(txn* t, struct _fcb* fcb);
void txf_loaded(struct _fcb* fcb);
bool txf_last_handle(struct _ccb* ccb);
NTSTATUS txf_refuse(PFILE_OBJECT FileObject);
NTSTATUS txf_can_park(txn* t, struct _file_ref* fileref);
NTSTATUS txf_park(txn* t, struct _file_ref* fileref, PIRP Irp);
void txf_delete(struct _file_ref* fileref, PIRP Irp);
NTSTATUS txf_save(txn* t, struct _file_ref* fileref);
NTSTATUS txf_before_change(PFILE_OBJECT FileObject, txn** pt);
void txf_after_change(txn* t);
void txf_recover(struct _device_extension* Vcb);
void txf_forget_volume(struct _device_extension* Vcb);
bool txf_is_private(struct _file_ref* fileref);
bool txf_may_clear(struct _file_ref* fileref, PIRP Irp);
bool txf_reserved(struct _file_ref* parent, PUNICODE_STRING name);
bool txf_hidden(struct _file_ref* dir, dir_child* dc);

// SPDX-License-Identifier: LGPL-3.0-or-later
