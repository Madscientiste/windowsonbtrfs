/* A small log for safe writes. Saving every tree takes milliseconds, and a program that asks for one
 * file to be safe should not wait for that. So its changes go in a log first, in the format of Linux's
 * tree log, and the next full save makes the log useless.
 *
 * The log only holds plain writes to files that the last full save knows. Anything else, such as a new
 * file or a rename, makes flush_file do a full save. Changes are only read here, never made.
 *
 * Locks: commit_lock (one writer of the log), then tree_lock, then the file's resource. */

#include "btrfs_drv.h"

#define TREE_LOG_OBJECTID 0xfffffffffffffffa

// One node points to every leaf, and a full save has to stay short.
#define MAX_LOG_LEAVES 200

#define MAX_LOG_CSUM_ITEM 1024
#define MAX_TREE_LEVEL 8

typedef struct {
    LIST_ENTRY list_entry;
    uint64_t address;
} log_block;

typedef struct {
    log_block* block;
    bool dirty;
    uint8_t* data;
} log_leaf;

typedef struct {
    LIST_ENTRY list_entry;
    uint64_t root_id;
    root* root;
    log_block* top; // only when there is more than one leaf
    uint64_t address;
    uint8_t level;
    bool dirty;
    ULONG count, capacity;
    log_leaf* leaves;
} log_tree;

typedef struct {
    ULONG leaf, slot;
} log_pos;

typedef struct {
    LIST_ENTRY list_entry;
    fcb* fcb;
    file_ref* fileref;
    PIRP Irp; // completed once the file is safe, when nobody waits for it
    LONG commits;
    NTSTATUS Status;
    bool done;
    bool full; // the log can't hold this, so save everything
} log_request;

#define leaf_header(l) ((struct btrfs_header*)(l)->data)
#define leaf_items(l) ((struct btrfs_item*)((l)->data + sizeof(struct btrfs_header)))
#define leaf_body(l) ((l)->data + sizeof(struct btrfs_header))

static int compare_keys(const struct btrfs_key* a, const struct btrfs_key* b) {
    if (a->objectid != b->objectid)
        return a->objectid < b->objectid ? -1 : 1;

    if (a->type != b->type)
        return a->type < b->type ? -1 : 1;

    if (a->offset != b->offset)
        return a->offset < b->offset ? -1 : 1;

    return 0;
}

static uint32_t leaf_data_start(device_extension* Vcb, log_leaf* l) {
    uint32_t n = leaf_header(l)->nritems;

    return n == 0 ? Vcb->superblock.nodesize - (uint32_t)sizeof(struct btrfs_header) : leaf_items(l)[n - 1].offset;
}

static bool leaf_has_room(device_extension* Vcb, log_leaf* l, uint32_t size) {
    return leaf_data_start(Vcb, l) >= (leaf_header(l)->nritems + 1) * sizeof(struct btrfs_item) + size;
}

static void leaf_insert(device_extension* Vcb, log_leaf* l, ULONG slot, const struct btrfs_key* key, const void* data, uint32_t size) {
    struct btrfs_item* items = leaf_items(l);
    uint8_t* body = leaf_body(l);
    uint32_t n = leaf_header(l)->nritems, start = leaf_data_start(Vcb, l);
    uint32_t end = slot == 0 ? Vcb->superblock.nodesize - (uint32_t)sizeof(struct btrfs_header) : items[slot - 1].offset;

    RtlMoveMemory(body + start - size, body + start, end - start);

    for (ULONG i = slot; i < n; i++) {
        items[i].offset -= size;
    }

    RtlMoveMemory(&items[slot + 1], &items[slot], (n - slot) * sizeof(struct btrfs_item));

    items[slot].key = *key;
    items[slot].offset = end - size;
    items[slot].size = size;
    RtlCopyMemory(body + end - size, data, size);

    leaf_header(l)->nritems++;
    l->dirty = true;
}

static void leaf_delete(device_extension* Vcb, log_leaf* l, ULONG slot) {
    struct btrfs_item* items = leaf_items(l);
    uint8_t* body = leaf_body(l);
    uint32_t n = leaf_header(l)->nritems, start = leaf_data_start(Vcb, l);
    uint32_t size = items[slot].size, offset = items[slot].offset;

    RtlMoveMemory(body + start + size, body + start, offset - start);

    for (ULONG i = slot + 1; i < n; i++) {
        items[i].offset += size;
    }

    RtlMoveMemory(&items[slot], &items[slot + 1], (n - slot - 1) * sizeof(struct btrfs_item));

    leaf_header(l)->nritems--;
    l->dirty = true;
}

static NTSTATUS add_leaf(device_extension* Vcb, log_tree* t, ULONG at) {
    uint8_t* data;

    if (t->count == t->capacity) {
        ULONG capacity = t->capacity == 0 ? 8 : t->capacity * 2;
        log_leaf* leaves = ExAllocatePoolWithTag(PagedPool, capacity * sizeof(log_leaf), ALLOC_TAG);

        if (!leaves)
            return STATUS_INSUFFICIENT_RESOURCES;

        if (t->leaves) {
            RtlCopyMemory(leaves, t->leaves, t->count * sizeof(log_leaf));
            ExFreePool(t->leaves);
        }

        t->leaves = leaves;
        t->capacity = capacity;
    }

    data = ExAllocatePoolWithTag(PagedPool, Vcb->superblock.nodesize, ALLOC_TAG);
    if (!data)
        return STATUS_INSUFFICIENT_RESOURCES;

    RtlZeroMemory(data, Vcb->superblock.nodesize);
    RtlMoveMemory(&t->leaves[at + 1], &t->leaves[at], (t->count - at) * sizeof(log_leaf));

    t->leaves[at].block = NULL;
    t->leaves[at].dirty = true;
    t->leaves[at].data = data;
    t->count++;

    return STATUS_SUCCESS;
}

// Gives the place of the first item that is not before key.
static log_pos find_in_log(log_tree* t, const struct btrfs_key* key) {
    log_pos pos = { 0, 0 };
    ULONG low = 0, high = t->count;

    while (high - low > 1) {
        ULONG mid = (low + high) / 2;

        if (compare_keys(&leaf_items(&t->leaves[mid])[0].key, key) <= 0)
            low = mid;
        else
            high = mid;
    }

    pos.leaf = low;

    if (t->count == 0)
        return pos;

    low = 0;
    high = leaf_header(&t->leaves[pos.leaf])->nritems;

    while (low < high) {
        ULONG mid = (low + high) / 2;

        if (compare_keys(&leaf_items(&t->leaves[pos.leaf])[mid].key, key) < 0)
            low = mid + 1;
        else
            high = mid;
    }

    pos.slot = low;

    return pos;
}

static struct btrfs_item* log_item(log_tree* t, log_pos* pos) {
    while (pos->leaf < t->count) {
        if (pos->slot < leaf_header(&t->leaves[pos->leaf])->nritems)
            return &leaf_items(&t->leaves[pos->leaf])[pos->slot];

        pos->leaf++;
        pos->slot = 0;
    }

    return NULL;
}

static struct btrfs_item* previous_log_item(log_tree* t, log_pos* pos) {
    while (pos->slot == 0) {
        if (pos->leaf == 0)
            return NULL;

        pos->leaf--;

        if (pos->leaf < t->count)
            pos->slot = leaf_header(&t->leaves[pos->leaf])->nritems;
    }

    pos->slot--;

    return &leaf_items(&t->leaves[pos->leaf])[pos->slot];
}

static void* log_item_data(log_tree* t, const log_pos* pos) {
    log_leaf* l = &t->leaves[pos->leaf];

    return leaf_body(l) + leaf_items(l)[pos->slot].offset;
}

static void delete_from_log(device_extension* Vcb, log_tree* t, const log_pos* pos) {
    log_leaf* l = &t->leaves[pos->leaf];

    leaf_delete(Vcb, l, pos->slot);
    t->dirty = true;

    if (leaf_header(l)->nritems > 0 || t->count == 1)
        return;

    if (l->block)
        InsertTailList(&Vcb->log.old_blocks, &l->block->list_entry);

    ExFreePool(l->data);
    t->count--;
    RtlMoveMemory(l, l + 1, (t->count - pos->leaf) * sizeof(log_leaf));
}

static NTSTATUS insert_in_log(device_extension* Vcb, log_tree* t, const struct btrfs_key* key, const void* data, uint32_t size) {
    NTSTATUS Status;
    log_pos pos;
    log_leaf *l, *l2;
    uint32_t n;

    if (sizeof(struct btrfs_header) + sizeof(struct btrfs_item) + size > Vcb->superblock.nodesize)
        return STATUS_INVALID_PARAMETER;

    // An item can need two more leaves.
    if (t->count + 2 > min(MAX_LOG_LEAVES, (Vcb->superblock.nodesize - sizeof(struct btrfs_header)) / sizeof(struct btrfs_key_ptr)))
        return STATUS_BUFFER_OVERFLOW;

    if (t->count == 0) {
        Status = add_leaf(Vcb, t, 0);
        if (!NT_SUCCESS(Status))
            return Status;
    }

    t->dirty = true;

    pos = find_in_log(t, key);
    l = &t->leaves[pos.leaf];
    n = leaf_header(l)->nritems;

    if (pos.slot < n && compare_keys(&leaf_items(l)[pos.slot].key, key) == 0) {
        leaf_delete(Vcb, l, pos.slot);
        n--;
    }

    if (leaf_has_room(Vcb, l, size)) {
        leaf_insert(Vcb, l, pos.slot, key, data, size);
        return STATUS_SUCCESS;
    }

    // Everything after the new item moves to a leaf of its own.
    if (pos.slot < n) {
        Status = add_leaf(Vcb, t, pos.leaf + 1);
        if (!NT_SUCCESS(Status))
            return Status;

        l = &t->leaves[pos.leaf];
        l2 = &t->leaves[pos.leaf + 1];

        for (ULONG i = pos.slot; i < n; i++) {
            struct btrfs_item* item = &leaf_items(l)[i];

            leaf_insert(Vcb, l2, i - pos.slot, &item->key, leaf_body(l) + item->offset, item->size);
        }

        leaf_header(l)->nritems = pos.slot;
        l->dirty = true;

        if (leaf_has_room(Vcb, l, size)) {
            leaf_insert(Vcb, l, pos.slot, key, data, size);
            return STATUS_SUCCESS;
        }
    }

    if (pos.slot == 0) { // the leaf is empty now, so it always has room
        leaf_insert(Vcb, l, 0, key, data, size);
        return STATUS_SUCCESS;
    }

    Status = add_leaf(Vcb, t, pos.leaf + 1);
    if (!NT_SUCCESS(Status))
        return Status;

    leaf_insert(Vcb, &t->leaves[pos.leaf + 1], 0, key, data, size);

    return STATUS_SUCCESS;
}

static uint64_t file_extent_length(device_extension* Vcb, const struct btrfs_file_extent_item* ed) {
    return ed->type == BTRFS_FILE_EXTENT_INLINE ? sector_align(ed->ram_bytes, Vcb->superblock.sectorsize) : ed->num_bytes;
}

static void delete_extents_from_log(device_extension* Vcb, log_tree* t, uint64_t inode, uint64_t start, uint64_t end) {
    struct btrfs_key key = { .objectid = inode, .type = BTRFS_EXTENT_DATA_KEY, .offset = start };
    log_pos pos = find_in_log(t, &key), before = pos;
    struct btrfs_item* item = previous_log_item(t, &before);

    if (item && item->key.objectid == inode && item->key.type == BTRFS_EXTENT_DATA_KEY &&
        item->key.offset + file_extent_length(Vcb, log_item_data(t, &before)) > start)
        delete_from_log(Vcb, t, &before);

    while (true) {
        pos = find_in_log(t, &key);
        item = log_item(t, &pos);

        if (!item || item->key.objectid != inode || item->key.type != BTRFS_EXTENT_DATA_KEY || item->key.offset >= end)
            return;

        delete_from_log(Vcb, t, &pos);
    }
}

// Two checksum items must not overlap, so this only adds what the log does not have yet. A place on the
// disk is only used again after a full save, so what the log has is still right.
static NTSTATUS log_csums(device_extension* Vcb, log_tree* t, uint64_t start, uint64_t length, const uint8_t* csum) {
    NTSTATUS Status;
    struct btrfs_key key = { .objectid = BTRFS_EXTENT_CSUM_OBJECTID, .type = BTRFS_EXTENT_CSUM_KEY, .offset = start };
    uint64_t end = start + length;

    while (key.offset < end) {
        log_pos pos = find_in_log(t, &key), before = pos;
        struct btrfs_item* item = log_item(t, &pos);
        uint64_t stop = min(end, key.offset + ((uint64_t)(MAX_LOG_CSUM_ITEM / Vcb->csum_size) << Vcb->sector_shift));

        if (item && item->key.type == BTRFS_EXTENT_CSUM_KEY && item->key.objectid == BTRFS_EXTENT_CSUM_OBJECTID) {
            if (item->key.offset == key.offset) {
                key.offset += (uint64_t)(item->size / Vcb->csum_size) << Vcb->sector_shift;
                continue;
            }

            stop = min(stop, item->key.offset);
        }

        item = previous_log_item(t, &before);

        if (item && item->key.type == BTRFS_EXTENT_CSUM_KEY && item->key.objectid == BTRFS_EXTENT_CSUM_OBJECTID) {
            uint64_t covered = item->key.offset + ((uint64_t)(item->size / Vcb->csum_size) << Vcb->sector_shift);

            if (covered > key.offset) {
                key.offset = covered;
                continue;
            }
        }

        Status = insert_in_log(Vcb, t, &key, csum + (((key.offset - start) >> Vcb->sector_shift) * Vcb->csum_size),
                               (uint32_t)((stop - key.offset) >> Vcb->sector_shift) * Vcb->csum_size);
        if (!NT_SUCCESS(Status))
            return Status;

        key.offset = stop;
    }

    return STATUS_SUCCESS;
}

static bool can_log_file(fcb* fcb, file_ref* fr) {
    if (fcb->type != BTRFS_FT_REG_FILE || fcb->ads || fcb->deleted || fcb->created || fcb->no_log || fcb->rewrite_extents ||
        fcb->sd_dirty || fcb->atts_changed || fcb->reparse_xattr_changed || fcb->ea_changed || fcb->prop_compression_changed ||
        fcb->xattrs_changed || fcb->case_sensitive != fcb->case_sensitive_set || fcb->inode_item.nlink == 0 ||
        fcb->subvol->dropped)
        return false;

    // The log would bring back a change of a running transaction without the note that undoes it.
    if (fcb->txn_id != 0 && txf_conflict(fcb, NULL))
        return false;

    // The file has to be where the last full save has it.
    while (fr) {
        if (fr->dirty || fr->created || fr->deleted)
            return false;

        fr = fr->parent;
    }

    return true;
}

static NTSTATUS log_xattrs(device_extension* Vcb, log_tree* t, fcb* fcb, PIRP Irp) {
    NTSTATUS Status;
    struct btrfs_key searchkey = { .objectid = fcb->inode, .type = BTRFS_XATTR_ITEM_KEY, .offset = 0 };
    traverse_ptr tp, next_tp;

    Status = find_item(Vcb, fcb->subvol, &tp, &searchkey, false, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    while (tp.item->key.objectid < fcb->inode || (tp.item->key.objectid == fcb->inode && tp.item->key.type <= BTRFS_XATTR_ITEM_KEY)) {
        if (tp.item->key.objectid == fcb->inode && tp.item->key.type == BTRFS_XATTR_ITEM_KEY) {
            Status = insert_in_log(Vcb, t, &tp.item->key, tp.item->data, tp.item->size);
            if (!NT_SUCCESS(Status))
                return Status;
        }

        if (!find_next_item(Vcb, &tp, &next_tp, false, Irp))
            break;

        tp = next_tp;
    }

    return STATUS_SUCCESS;
}

static log_tree* get_log_tree(device_extension* Vcb, root* r) {
    LIST_ENTRY* le;
    log_tree* t;

    for (le = Vcb->log.trees.Flink; le != &Vcb->log.trees; le = le->Flink) {
        t = CONTAINING_RECORD(le, log_tree, list_entry);

        if (t->root_id == r->id)
            return t;

        if (t->root_id > r->id)
            break;
    }

    t = ExAllocatePoolWithTag(PagedPool, sizeof(log_tree), ALLOC_TAG);
    if (!t)
        return NULL;

    RtlZeroMemory(t, sizeof(log_tree));
    t->root_id = r->id;
    t->root = r;
    InsertTailList(le, &t->list_entry);

    return t;
}

static NTSTATUS log_file(device_extension* Vcb, fcb* fcb, PIRP Irp) {
    NTSTATUS Status;
    struct btrfs_key key = { .objectid = fcb->inode, .type = BTRFS_INODE_ITEM_KEY, .offset = 0 };
    LIST_ENTRY *le, *first = &fcb->changed_extents;
    log_tree* t = get_log_tree(Vcb, fcb->subvol);

    if (!t)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = insert_in_log(Vcb, t, &key, &fcb->inode_item, sizeof(struct btrfs_inode_item));
    if (!NT_SUCCESS(Status))
        return Status;

    if (fcb->log_generation != Vcb->superblock.generation) {
        // Linux deletes the attributes that the log doesn't have.
        Status = log_xattrs(Vcb, t, fcb, Irp);
        if (!NT_SUCCESS(Status))
            return Status;
    }

    // What changed since the last time is at the end of the list.
    while (first->Blink != &fcb->changed_extents) {
        if (fcb->log_generation == Vcb->superblock.generation && CONTAINING_RECORD(first->Blink, extent, changed)->logged)
            break;

        first = first->Blink;
    }

    for (le = first; le != &fcb->changed_extents; le = le->Flink) {
        extent* ext = CONTAINING_RECORD(le, extent, changed);
        struct btrfs_file_extent_item* ed = &ext->extent_data;

        ext->logged = true;

        // What made a hole, such as a shorter file, has set no_log or rewrite_extents.
        if (ext->ignore)
            continue;

        key.type = BTRFS_EXTENT_DATA_KEY;
        key.offset = ext->offset;

        delete_extents_from_log(Vcb, t, fcb->inode, ext->offset, ext->offset + file_extent_length(Vcb, ed));

        Status = insert_in_log(Vcb, t, &key, ed, ext->datalen);
        if (!NT_SUCCESS(Status))
            return Status;

        if (ed->type != BTRFS_FILE_EXTENT_INLINE && ed->disk_num_bytes != 0) {
            chunk* c = get_chunk_from_address(Vcb, ed->disk_bytenr);

            // The last full save doesn't have this part of the disk.
            if (!c || c->created)
                return STATUS_NOT_SUPPORTED;

            // Part of a stripe can still be only in memory.
            if (c->chunk_item->type & (BTRFS_BLOCK_GROUP_RAID5 | BTRFS_BLOCK_GROUP_RAID6))
                return STATUS_NOT_SUPPORTED;

            if (ed->type == BTRFS_FILE_EXTENT_REG && ext->csum && !ext->csum_saved) {
                if (ed->compression == BTRFS_COMPRESS_NONE)
                    Status = log_csums(Vcb, t, ed->disk_bytenr + ed->offset, ed->num_bytes, ext->csum);
                else
                    Status = log_csums(Vcb, t, ed->disk_bytenr, ed->disk_num_bytes, ext->csum);

                if (!NT_SUCCESS(Status))
                    return Status;
            }
        }
    }

    fcb->log_generation = Vcb->superblock.generation;

    return STATUS_SUCCESS;
}

static log_block* take_block(device_extension* Vcb) {
    log_block* b;

    if (!IsListEmpty(&Vcb->log.free_blocks))
        return CONTAINING_RECORD(RemoveHeadList(&Vcb->log.free_blocks), log_block, list_entry);

    b = ExAllocatePoolWithTag(PagedPool, sizeof(log_block), ALLOC_TAG);
    if (!b)
        return NULL;

    ExAcquireResourceSharedLite(&Vcb->chunk_lock, true);

    for (LIST_ENTRY* le = Vcb->chunks.Flink; le != &Vcb->chunks; le = le->Flink) {
        chunk* c = CONTAINING_RECORD(le, chunk, list_entry);
        bool found = false;

        if (c->readonly || c->reloc || c->created || c->chunk_item->type != Vcb->metadata_flags)
            continue;

        acquire_chunk_lock(c, Vcb);

        if (find_metadata_address_in_chunk(Vcb, c, &b->address))
            found = NT_SUCCESS(space_list_subtract(c, b->address, Vcb->superblock.nodesize, NULL));

        release_chunk_lock(c, Vcb);

        if (found) {
            ExReleaseResourceLite(&Vcb->chunk_lock);
            return b;
        }
    }

    ExReleaseResourceLite(&Vcb->chunk_lock);
    ExFreePool(b);

    return NULL;
}

// Gives a changed block a new place, because the log on the disk still uses the old one.
static NTSTATUS move_block(device_extension* Vcb, log_block** block) {
    log_block* b = take_block(Vcb);

    if (!b)
        return STATUS_DISK_FULL;

    if (*block)
        InsertTailList(&Vcb->log.old_blocks, &(*block)->list_entry);

    *block = b;

    return STATUS_SUCCESS;
}

static NTSTATUS add_log_write(device_extension* Vcb, LIST_ENTRY* tree_writes, uint64_t address, uint8_t level, uint8_t** pdata) {
    tree_write* tw = ExAllocatePoolWithTag(PagedPool, sizeof(tree_write), ALLOC_TAG);
    struct btrfs_header* th;

    if (!tw)
        return STATUS_INSUFFICIENT_RESOURCES;

    tw->data = ExAllocatePoolWithTag(NonPagedPool, Vcb->superblock.nodesize, ALLOC_TAG);
    if (!tw->data) {
        ExFreePool(tw);
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    if (*pdata)
        RtlCopyMemory(tw->data, *pdata, Vcb->superblock.nodesize);
    else
        RtlZeroMemory(tw->data, Vcb->superblock.nodesize);

    th = (struct btrfs_header*)tw->data;
    RtlCopyMemory(th->fsid, Vcb->superblock.metadata_uuid, BTRFS_UUID_SIZE);
    RtlCopyMemory(th->chunk_tree_uuid, Vcb->log.chunk_tree_uuid, BTRFS_UUID_SIZE);
    th->bytenr = address;
    th->flags = BTRFS_HEADER_FLAG_WRITTEN | (BTRFS_MIXED_BACKREF_REV << BTRFS_BACKREF_REV_SHIFT);
    th->generation = Vcb->superblock.generation;
    th->owner = TREE_LOG_OBJECTID;
    th->level = level;

    tw->address = address;
    tw->length = Vcb->superblock.nodesize;
    tw->allocated = false;
    InsertTailList(tree_writes, &tw->list_entry);

    *pdata = tw->data;

    return STATUS_SUCCESS;
}

static NTSTATUS prepare_log_tree(device_extension* Vcb, log_tree* t, LIST_ENTRY* tree_writes) {
    NTSTATUS Status;
    uint8_t* data;

    for (ULONG i = 0; i < t->count; i++) {
        log_leaf* l = &t->leaves[i];

        if (!l->dirty)
            continue;

        Status = move_block(Vcb, &l->block);
        if (!NT_SUCCESS(Status))
            return Status;

        data = l->data;

        Status = add_log_write(Vcb, tree_writes, l->block->address, 0, &data);
        if (!NT_SUCCESS(Status))
            return Status;

        calc_tree_checksum(Vcb, (struct btrfs_header*)data);
        l->dirty = false;
    }

    if (t->count == 1) {
        t->address = t->leaves[0].block->address;
        t->level = 0;
    } else {
        struct btrfs_key_ptr* ptrs;

        Status = move_block(Vcb, &t->top);
        if (!NT_SUCCESS(Status))
            return Status;

        data = NULL;

        Status = add_log_write(Vcb, tree_writes, t->top->address, 1, &data);
        if (!NT_SUCCESS(Status))
            return Status;

        ptrs = (struct btrfs_key_ptr*)(data + sizeof(struct btrfs_header));

        for (ULONG i = 0; i < t->count; i++) {
            ptrs[i].key = leaf_items(&t->leaves[i])[0].key;
            ptrs[i].blockptr = t->leaves[i].block->address;
            ptrs[i].generation = Vcb->superblock.generation;
        }

        ((struct btrfs_header*)data)->nritems = t->count;
        calc_tree_checksum(Vcb, (struct btrfs_header*)data);

        t->address = t->top->address;
        t->level = 1;
    }

    t->dirty = false;

    return STATUS_SUCCESS;
}

static NTSTATUS write_log(device_extension* Vcb) {
    NTSTATUS Status;
    LIST_ENTRY tree_writes;
    log_leaf top;
    uint8_t* data = NULL;
    ULONG n = 0;
    bool dirty = false;

    for (LIST_ENTRY* le = Vcb->log.trees.Flink; le != &Vcb->log.trees; le = le->Flink) {
        dirty |= CONTAINING_RECORD(le, log_tree, list_entry)->dirty;
    }

    if (!dirty)
        return flush_disk_caches(Vcb);

    InitializeListHead(&tree_writes);

    Status = move_block(Vcb, (log_block**)&Vcb->log.root_block);
    if (!NT_SUCCESS(Status))
        return Status;

    Status = add_log_write(Vcb, &tree_writes, ((log_block*)Vcb->log.root_block)->address, 0, &data);
    if (!NT_SUCCESS(Status))
        goto end;

    top.data = data;

    for (LIST_ENTRY* le = Vcb->log.trees.Flink; le != &Vcb->log.trees; le = le->Flink) {
        log_tree* t = CONTAINING_RECORD(le, log_tree, list_entry);
        struct btrfs_key key = { .objectid = TREE_LOG_OBJECTID, .type = BTRFS_ROOT_ITEM_KEY, .offset = t->root_id };
        struct btrfs_root_item ri;

        if (t->dirty) {
            Status = prepare_log_tree(Vcb, t, &tree_writes);
            if (!NT_SUCCESS(Status))
                goto end;
        }

        RtlZeroMemory(&ri, sizeof(ri));
        ri.inode.generation = 1;
        ri.inode.size = 3;
        ri.inode.nbytes = Vcb->superblock.nodesize;
        ri.inode.nlink = 1;
        ri.inode.mode = __S_IFDIR | 0755;
        ri.generation = ri.generation_v2 = Vcb->superblock.generation;
        ri.bytenr = t->address;
        ri.level = t->level;
        ri.bytes_used = Vcb->superblock.nodesize;

        if (!leaf_has_room(Vcb, &top, sizeof(ri))) {
            Status = STATUS_BUFFER_OVERFLOW;
            goto end;
        }

        leaf_insert(Vcb, &top, n++, &key, &ri, sizeof(ri));
    }

    calc_tree_checksum(Vcb, (struct btrfs_header*)data);

    Status = do_tree_writes(Vcb, &tree_writes, false);
    if (!NT_SUCCESS(Status))
        goto end;

    // This also makes the contents of the files safe, before anything points to them.
    Status = write_log_superblock(Vcb, ((log_block*)Vcb->log.root_block)->address, 0);
    if (!NT_SUCCESS(Status))
        goto end;

    while (!IsListEmpty(&Vcb->log.old_blocks)) {
        InsertTailList(&Vcb->log.free_blocks, RemoveHeadList(&Vcb->log.old_blocks));
    }

end:
    while (!IsListEmpty(&tree_writes)) {
        tree_write* tw = CONTAINING_RECORD(RemoveHeadList(&tree_writes), tree_write, list_entry);

        ExFreePool(tw->data);
        ExFreePool(tw);
    }

    return Status;
}

static void free_log_tree(log_tree* t) {
    for (ULONG i = 0; i < t->count; i++) {
        ExFreePool(t->leaves[i].data);
    }

    if (t->leaves)
        ExFreePool(t->leaves);

    ExFreePool(t);
}

static void release_block(device_extension* Vcb, log_block* b) {
    chunk* c = get_chunk_from_address(Vcb, b->address);

    if (c) {
        acquire_chunk_lock(c, Vcb);
        space_list_add(c, b->address, Vcb->superblock.nodesize, NULL);
        release_chunk_lock(c, Vcb);
    }

    ExFreePool(b);
}

void init_log(device_extension* Vcb) {
    ExInitializeFastMutex(&Vcb->log.mutex);
    InitializeListHead(&Vcb->log.requests);
    InitializeListHead(&Vcb->log.trees);
    InitializeListHead(&Vcb->log.free_blocks);
    InitializeListHead(&Vcb->log.old_blocks);
}

// A full save calls this before it starts. The blocks come back once it is over.
void discard_log(_Requires_exclusive_lock_held_(_Curr_->tree_lock) device_extension* Vcb) {
    while (!IsListEmpty(&Vcb->log.trees)) {
        log_tree* t = CONTAINING_RECORD(RemoveHeadList(&Vcb->log.trees), log_tree, list_entry);

        for (ULONG i = 0; i < t->count; i++) {
            if (t->leaves[i].block)
                release_block(Vcb, t->leaves[i].block);
        }

        if (t->top)
            release_block(Vcb, t->top);

        free_log_tree(t);
    }

    while (!IsListEmpty(&Vcb->log.free_blocks)) {
        release_block(Vcb, CONTAINING_RECORD(RemoveHeadList(&Vcb->log.free_blocks), log_block, list_entry));
    }

    while (!IsListEmpty(&Vcb->log.old_blocks)) {
        release_block(Vcb, CONTAINING_RECORD(RemoveHeadList(&Vcb->log.old_blocks), log_block, list_entry));
    }

    if (Vcb->log.root_block) {
        release_block(Vcb, Vcb->log.root_block);
        Vcb->log.root_block = NULL;
    }

    Vcb->log.broken = false;
}

// Handles every request there is, for all who wait. Leaves the ones with an Irp in later.
static void handle_requests(_Requires_exclusive_lock_held_(_Curr_->commit_lock) device_extension* Vcb, LIST_ENTRY* later) {
    NTSTATUS Status = STATUS_SUCCESS;
    LIST_ENTRY list, *requests = &list;
    bool write = false;

    InitializeListHead(later);
    InitializeListHead(requests);

    ExAcquireFastMutex(&Vcb->log.mutex);

    while (!IsListEmpty(&Vcb->log.requests)) {
        InsertTailList(requests, RemoveHeadList(&Vcb->log.requests));
    }

    ExReleaseFastMutex(&Vcb->log.mutex);

    ExAcquireResourceSharedLite(&Vcb->tree_lock, true);

    for (LIST_ENTRY* le = requests->Flink; le != requests; le = le->Flink) {
        log_request* req = CONTAINING_RECORD(le, log_request, list_entry);

        // A full save that started after this request has saved its file too.
        if (Vcb->commits != req->commits) {
            req->Status = Vcb->commit_status;
            req->done = true;
            continue;
        }

        if (Vcb->log.broken || Vcb->readonly) {
            req->full = true;
            continue;
        }

        ExAcquireResourceSharedLite(&Vcb->fileref_lock, true);
        ExAcquireResourceSharedLite(req->fcb->Header.Resource, true);
        req->full = !can_log_file(req->fcb, req->fileref);
        ExReleaseResourceLite(&Vcb->fileref_lock);

        if (!req->full && req->fcb->dirty) {
            Status = log_file(Vcb, req->fcb, NULL);

            if (!NT_SUCCESS(Status)) {
                req->full = true;
                Vcb->log.broken = true;
            }
        }

        ExReleaseResourceLite(req->fcb->Header.Resource);

        write |= !req->full;
    }

    if (write) {
        if (!Vcb->log.broken)
            Status = write_log(Vcb);

        if (Vcb->log.broken || !NT_SUCCESS(Status))
            Vcb->log.broken = true;
    }

    ExReleaseResourceLite(&Vcb->tree_lock);

    while (!IsListEmpty(requests)) {
        log_request* req = CONTAINING_RECORD(RemoveHeadList(requests), log_request, list_entry);

        if (!req->done && !req->full) {
            req->full = Vcb->log.broken;
            req->Status = STATUS_SUCCESS;
        }

        req->done = true;

        if (req->Irp)
            InsertTailList(later, &req->list_entry);
    }
}

static void complete_requests(device_extension* Vcb, LIST_ENTRY* later) {
    while (!IsListEmpty(later)) {
        log_request* req = CONTAINING_RECORD(RemoveHeadList(later), log_request, list_entry);
        NTSTATUS Status = req->full ? do_flush(Vcb) : req->Status;

        if (!NT_SUCCESS(Status)) {
            req->Irp->IoStatus.Status = Status;
            req->Irp->IoStatus.Information = 0;
        }

        IoCompleteRequest(req->Irp, IO_DISK_INCREMENT);
        ExFreePool(req);
    }
}

_Function_class_(WORKER_THREAD_ROUTINE)
static void __stdcall log_worker(void* context) {
    device_extension* Vcb = context;
    PDEVICE_OBJECT devobj = Vcb->devobj;
    LIST_ENTRY later;
    bool more = true;

    FsRtlEnterFileSystem();

    while (more) {
        ExAcquireResourceExclusiveLite(&Vcb->commit_lock, true);
        handle_requests(Vcb, &later);
        ExReleaseResourceLite(&Vcb->commit_lock);

        complete_requests(Vcb, &later);

        ExAcquireFastMutex(&Vcb->log.mutex);
        more = Vcb->log.working = !IsListEmpty(&Vcb->log.requests);
        ExReleaseFastMutex(&Vcb->log.mutex);
    }

    FsRtlExitFileSystem();

    ObDereferenceObject(devobj);
}

static bool can_try_log(device_extension* Vcb, PFILE_OBJECT FileObject, PIRP Irp) {
    fcb* fcb = FileObject->FsContext;
    ccb* ccb = FileObject->FsContext2;

    // The registry comes in here as KernelMode. The boot loader reads it, and it doesn't know the log.
    return Vcb->log.usable && !Vcb->removing && Irp->RequestorMode != KernelMode && !Vcb->readonly && fcb->type == BTRFS_FT_REG_FILE && !fcb->ads &&
           !fcb->created && ccb && ccb->fileref && !ExIsResourceAcquiredSharedLite(&Vcb->tree_lock) &&
           !ExIsResourceAcquiredSharedLite(fcb->Header.Resource);
}

// Completes Irp once the file is safe. Programs that write many parts at once don't wait for each one then.
bool flush_file_later(device_extension* Vcb, PFILE_OBJECT FileObject, PIRP Irp) {
    log_request* req;
    bool start;

    if (!can_try_log(Vcb, FileObject, Irp))
        return false;

    req = ExAllocatePoolWithTag(NonPagedPool, sizeof(log_request), ALLOC_TAG);
    if (!req)
        return false;

    req->fcb = FileObject->FsContext;
    req->fileref = ((ccb*)FileObject->FsContext2)->fileref;
    req->Irp = Irp;
    req->commits = Vcb->commits;
    req->done = req->full = false;

    IoMarkIrpPending(Irp);

    ExAcquireFastMutex(&Vcb->log.mutex);
    InsertTailList(&Vcb->log.requests, &req->list_entry);
    start = !Vcb->log.working;
    Vcb->log.working = true;
    ExReleaseFastMutex(&Vcb->log.mutex);

    if (start) {
        ObReferenceObject(Vcb->devobj);
        ExInitializeWorkItem(&Vcb->log.work, log_worker, Vcb);
        ExQueueWorkItem(&Vcb->log.work, CriticalWorkQueue);
    }

    return true;
}

// Makes one file safe. The caller has written its cached data already.
NTSTATUS flush_file(device_extension* Vcb, PFILE_OBJECT FileObject, PIRP Irp) {
    log_request req;
    LIST_ENTRY later;

    if (!can_try_log(Vcb, FileObject, Irp))
        return do_flush(Vcb);

    req.fcb = FileObject->FsContext;
    req.fileref = ((ccb*)FileObject->FsContext2)->fileref;
    req.Irp = NULL;
    req.commits = Vcb->commits;
    req.done = req.full = false;

    ExAcquireFastMutex(&Vcb->log.mutex);
    InsertTailList(&Vcb->log.requests, &req.list_entry);
    ExReleaseFastMutex(&Vcb->log.mutex);

    ExAcquireResourceExclusiveLite(&Vcb->commit_lock, true);

    InitializeListHead(&later);

    if (!req.done)
        handle_requests(Vcb, &later);

    ExReleaseResourceLite(&Vcb->commit_lock);

    complete_requests(Vcb, &later);

    return req.full ? do_flush(Vcb) : req.Status;
}

// Reads a tree of the log, and remembers which blocks it uses.
static bool log_block_is_valid(device_extension* Vcb, log_tree* t, struct btrfs_header* th, uint8_t level) {
    uint32_t space = Vcb->superblock.nodesize - sizeof(struct btrfs_header);
    struct btrfs_item* items = (struct btrfs_item*)(th + 1);

    if (level >= MAX_TREE_LEVEL || th->level != level || th->owner != TREE_LOG_OBJECTID)
        return false;

    if (level > 0)
        return th->nritems > 0 && th->nritems <= space / sizeof(struct btrfs_key_ptr);

    if (th->nritems > space / sizeof(struct btrfs_item))
        return false;

    for (uint32_t i = 0; i < th->nritems; i++) {
        if (items[i].offset < th->nritems * sizeof(struct btrfs_item) || items[i].offset > space || items[i].size > space - items[i].offset)
            return false;

        if (i > 0 && compare_keys(&items[i - 1].key, &items[i].key) >= 0)
            return false;
    }

    if (t->count > 0 && th->nritems > 0) {
        log_leaf* last = &t->leaves[t->count - 1];

        return compare_keys(&leaf_items(last)[leaf_header(last)->nritems - 1].key, &items[0].key) < 0;
    }

    return true;
}

static NTSTATUS read_log_tree(device_extension* Vcb, log_tree* t, uint64_t address, uint64_t generation, uint8_t level, bool top, PIRP Irp) {
    NTSTATUS Status;
    uint8_t* buf;
    struct btrfs_header* th;
    log_block* b;

    buf = ExAllocatePoolWithTag(NonPagedPool, Vcb->superblock.nodesize, ALLOC_TAG);
    if (!buf)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = read_data(Vcb, address, Vcb->superblock.nodesize, NULL, true, buf, NULL, NULL, Irp, generation, false, NormalPagePriority);
    if (!NT_SUCCESS(Status))
        goto end;

    th = (struct btrfs_header*)buf;

    if (!log_block_is_valid(Vcb, t, th, level)) {
        Status = STATUS_INTERNAL_ERROR;
        goto end;
    }

    b = ExAllocatePoolWithTag(PagedPool, sizeof(log_block), ALLOC_TAG);
    if (!b) {
        Status = STATUS_INSUFFICIENT_RESOURCES;
        goto end;
    }

    b->address = address;
    InsertTailList(&Vcb->log.old_blocks, &b->list_entry);

    if (level == 0) {
        if (th->nritems == 0 && !top) {
            Status = STATUS_INTERNAL_ERROR;
            goto end;
        }

        Status = add_leaf(Vcb, t, t->count);
        if (NT_SUCCESS(Status))
            RtlCopyMemory(t->leaves[t->count - 1].data, buf, Vcb->superblock.nodesize);
    } else {
        struct btrfs_key_ptr* ptrs = (struct btrfs_key_ptr*)(buf + sizeof(struct btrfs_header));

        for (uint32_t i = 0; i < th->nritems; i++) {
            Status = read_log_tree(Vcb, t, ptrs[i].blockptr, ptrs[i].generation, level - 1, false, Irp);
            if (!NT_SUCCESS(Status))
                break;
        }
    }

end:
    ExFreePool(buf);

    return Status;
}

static NTSTATUS keep_space_of_log(device_extension* Vcb) {
    for (LIST_ENTRY* le = Vcb->log.old_blocks.Flink; le != &Vcb->log.old_blocks; le = le->Flink) {
        log_block* b = CONTAINING_RECORD(le, log_block, list_entry);
        NTSTATUS Status = STATUS_SUCCESS;
        chunk* c = get_chunk_from_address(Vcb, b->address);

        if (!c)
            return STATUS_INTERNAL_ERROR;

        acquire_chunk_lock(c, Vcb);

        if (!c->cache_loaded)
            Status = load_cache_chunk(Vcb, c, NULL);

        if (NT_SUCCESS(Status))
            Status = space_list_subtract(c, b->address, Vcb->superblock.nodesize, NULL);

        release_chunk_lock(c, Vcb);

        if (!NT_SUCCESS(Status))
            return Status;
    }

    return STATUS_SUCCESS;
}

static uint8_t* csums_from_log(device_extension* Vcb, log_tree* t, uint64_t start, uint64_t length) {
    struct btrfs_key key = { .objectid = BTRFS_EXTENT_CSUM_OBJECTID, .type = BTRFS_EXTENT_CSUM_KEY, .offset = start };
    uint8_t* csum = ExAllocatePoolWithTag(PagedPool, (ULONG)((length >> Vcb->sector_shift) * Vcb->csum_size), ALLOC_TAG);
    uint64_t end = start + length;

    if (!csum)
        return NULL;

    while (key.offset < end) {
        log_pos pos = find_in_log(t, &key);
        struct btrfs_item* item = log_item(t, &pos);
        uint64_t covered, from;

        if (!item || compare_keys(&item->key, &key) != 0) {
            item = previous_log_item(t, &pos);

            if (!item || item->key.objectid != key.objectid || item->key.type != key.type)
                goto missing;
        }

        covered = item->key.offset + ((uint64_t)(item->size / Vcb->csum_size) << Vcb->sector_shift);
        if (covered <= key.offset)
            goto missing;

        covered = min(covered, end);
        from = (key.offset - item->key.offset) >> Vcb->sector_shift;

        RtlCopyMemory(csum + (((key.offset - start) >> Vcb->sector_shift) * Vcb->csum_size),
                      (uint8_t*)log_item_data(t, &pos) + (from * Vcb->csum_size),
                      (ULONG)(((covered - key.offset) >> Vcb->sector_shift) * Vcb->csum_size));

        key.offset = covered;
    }

    return csum;

missing:
    ExFreePool(csum);

    return NULL;
}

static bool extent_item_is_valid(device_extension* Vcb, uint64_t offset, struct btrfs_file_extent_item* ed, uint16_t size) {
    uint64_t mask = Vcb->superblock.sectorsize - 1;

    if (size < offsetof(struct btrfs_file_extent_item, disk_bytenr) || ed->encryption != 0 || ed->other_encoding != 0)
        return false;

    if (ed->type == BTRFS_FILE_EXTENT_INLINE)
        return offset == 0 && ed->ram_bytes > 0 && ed->ram_bytes <= Vcb->superblock.nodesize &&
               (ed->compression != BTRFS_COMPRESS_NONE || size - offsetof(struct btrfs_file_extent_item, disk_bytenr) == ed->ram_bytes);

    if ((ed->type != BTRFS_FILE_EXTENT_REG && ed->type != BTRFS_FILE_EXTENT_PREALLOC) || size != sizeof(struct btrfs_file_extent_item))
        return false;

    if ((offset | ed->disk_bytenr | ed->disk_num_bytes | ed->offset | ed->num_bytes) & mask || ed->num_bytes == 0 || offset + ed->num_bytes < offset)
        return false;

    return ed->disk_num_bytes == 0 || (ed->offset <= ed->ram_bytes && ed->num_bytes <= ed->ram_bytes - ed->offset &&
                                       (ed->compression != BTRFS_COMPRESS_NONE || ed->ram_bytes == ed->disk_num_bytes));
}

static NTSTATUS replay_extent(device_extension* Vcb, log_tree* t, fcb* fcb, uint64_t offset, struct btrfs_file_extent_item* ed, uint16_t size, PIRP Irp) {
    NTSTATUS Status;
    bool nodatasum = fcb->inode_item.flags & BTRFS_INODE_NODATASUM, saved = false, added = false;
    uint8_t* csum = NULL;
    chunk* c;

    if (!extent_item_is_valid(Vcb, offset, ed, size))
        return STATUS_INTERNAL_ERROR;

    Status = excise_extents(Vcb, fcb, offset, offset + file_extent_length(Vcb, ed), Irp, NULL);
    if (!NT_SUCCESS(Status))
        return Status;

    if (ed->type == BTRFS_FILE_EXTENT_INLINE) {
        fcb->inode_item.nbytes += ed->ram_bytes;

        return add_extent_to_fcb(fcb, offset, ed, size, false, NULL, NULL);
    }

    if (ed->disk_num_bytes == 0)
        return STATUS_SUCCESS;

    c = get_chunk_from_address(Vcb, ed->disk_bytenr);
    if (!c || ed->disk_num_bytes > c->offset + c->chunk_item->length - ed->disk_bytenr)
        return STATUS_INTERNAL_ERROR;

    ExAcquireResourceExclusiveLite(&c->changed_extents_lock, true);

    for (LIST_ENTRY* le = c->changed_extents.Flink; le != &c->changed_extents; le = le->Flink) {
        changed_extent* ce = CONTAINING_RECORD(le, changed_extent, list_entry);

        if (ce->address == ed->disk_bytenr && ce->size == ed->disk_num_bytes) {
            saved = ce->old_count > 0;
            added = !saved;
            break;
        }
    }

    ExReleaseResourceLite(&c->changed_extents_lock);

    if (!saved && !added) {
        struct btrfs_key searchkey = { .objectid = ed->disk_bytenr, .type = BTRFS_EXTENT_ITEM_KEY, .offset = ed->disk_num_bytes };
        traverse_ptr tp;

        Status = find_item(Vcb, Vcb->extent_root, &tp, &searchkey, false, Irp);
        if (!NT_SUCCESS(Status))
            return Status;

        saved = compare_keys(&tp.item->key, &searchkey) == 0;
    }

    if (saved) {
        Status = update_changed_extent_ref(Vcb, c, ed->disk_bytenr, ed->disk_num_bytes, fcb->subvol->id, fcb->inode,
                                           offset - ed->offset, 1, nodatasum, false, Irp, NULL);
        if (!NT_SUCCESS(Status))
            return Status;
    } else {
        if (!added) {
            acquire_chunk_lock(c, Vcb);

            if (!c->cache_loaded)
                Status = load_cache_chunk(Vcb, c, NULL);

            if (NT_SUCCESS(Status))
                Status = space_list_subtract(c, ed->disk_bytenr, ed->disk_num_bytes, NULL);

            if (NT_SUCCESS(Status))
                c->used += ed->disk_num_bytes;

            release_chunk_lock(c, Vcb);

            if (!NT_SUCCESS(Status))
                return Status;
        }

        ExAcquireResourceExclusiveLite(&c->changed_extents_lock, true);
        Status = add_changed_extent_ref(c, ed->disk_bytenr, ed->disk_num_bytes, fcb->subvol->id, fcb->inode, offset - ed->offset, 1, nodatasum, NULL);
        ExReleaseResourceLite(&c->changed_extents_lock);

        if (!NT_SUCCESS(Status))
            return Status;
    }

    if (ed->type == BTRFS_FILE_EXTENT_REG && !nodatasum) {
        if (ed->compression == BTRFS_COMPRESS_NONE)
            csum = csums_from_log(Vcb, t, ed->disk_bytenr + ed->offset, ed->num_bytes);
        else
            csum = csums_from_log(Vcb, t, ed->disk_bytenr, ed->disk_num_bytes);

        if (!csum && !saved)
            WARN("the log has no checksums for the extent at %I64x\n", ed->disk_bytenr);
    }

    fcb->inode_item.nbytes += ed->num_bytes;

    return add_extent_to_fcb(fcb, offset, ed, size, false, csum, NULL);
}

// Linux also logs new files, names and attributes, and only Linux can bring those back.
static NTSTATUS can_replay(device_extension* Vcb, log_tree* t, PIRP Irp) {
    log_pos pos = { 0, 0 };
    struct btrfs_item* item;

    if (!t->root)
        return STATUS_NOT_SUPPORTED;

    for (; (item = log_item(t, &pos)); pos.slot++) {
        NTSTATUS Status;
        traverse_ptr tp;

        switch (item->key.type) {
            case BTRFS_EXTENT_DATA_KEY:
            case BTRFS_EXTENT_CSUM_KEY:
                continue;

            case BTRFS_INODE_ITEM_KEY:
                if (item->size < sizeof(struct btrfs_inode_item))
                    return STATUS_INTERNAL_ERROR;
                break;

            case BTRFS_INODE_REF_KEY:
            case BTRFS_INODE_EXTREF_KEY:
            case BTRFS_XATTR_ITEM_KEY:
            case BTRFS_DIR_ITEM_KEY:
            case BTRFS_DIR_INDEX_KEY:
                break;

            default:
                return STATUS_NOT_SUPPORTED;
        }

        Status = find_item(Vcb, t->root, &tp, &item->key, false, Irp);
        if (!NT_SUCCESS(Status))
            return Status;

        if (compare_keys(&tp.item->key, &item->key) != 0)
            return STATUS_NOT_SUPPORTED;

        if (item->key.type != BTRFS_INODE_ITEM_KEY &&
            (tp.item->size != item->size || RtlCompareMemory(tp.item->data, log_item_data(t, &pos), item->size) != item->size))
            return STATUS_NOT_SUPPORTED;
    }

    return STATUS_SUCCESS;
}

static NTSTATUS replay_file(device_extension* Vcb, log_tree* t, log_pos pos, PIRP Irp) {
    NTSTATUS Status;
    struct btrfs_item* item = log_item(t, &pos);
    struct btrfs_inode_item* ii = log_item_data(t, &pos);
    uint64_t inode = item->key.objectid, nbytes;
    fcb* fcb;

    // Linux also logs that a file merely exists, with generation 0.
    if (item->size < sizeof(struct btrfs_inode_item) || ii->generation == 0 || (ii->mode & __S_IFMT) != __S_IFREG)
        return STATUS_SUCCESS;

    Status = open_fcb(Vcb, t->root, inode, BTRFS_FT_REG_FILE, NULL, false, NULL, &fcb, PagedPool, Irp);
    if (!NT_SUCCESS(Status))
        return Status;

    nbytes = fcb->inode_item.nbytes;
    ii->nlink = fcb->inode_item.nlink;
    RtlCopyMemory(&fcb->inode_item, ii, sizeof(struct btrfs_inode_item));
    fcb->inode_item.nbytes = nbytes;

    // The flush would stamp them with the logged sequence, which Linux raised for the new data.
    purge_kernel_eas(fcb);

    Status = excise_extents(Vcb, fcb, sector_align(ii->size, Vcb->superblock.sectorsize), WHOLE_FILE, Irp, NULL);
    if (!NT_SUCCESS(Status))
        goto end;

    for (pos.slot++; (item = log_item(t, &pos)) && item->key.objectid == inode; pos.slot++) {
        if (item->key.type != BTRFS_EXTENT_DATA_KEY)
            continue;

        Status = replay_extent(Vcb, t, fcb, item->key.offset, log_item_data(t, &pos), (uint16_t)item->size, Irp);
        if (!NT_SUCCESS(Status))
            goto end;
    }

    // A save frees what the unique pieces of an extent leave unused, but another file in the log can use it.
    for (LIST_ENTRY* le = fcb->extents.Flink; le != &fcb->extents; le = le->Flink) {
        CONTAINING_RECORD(le, extent, list_entry)->unique = false;
    }

    fcb->inode_item_changed = true;
    fcb->extents_changed = true;
    fcb->rewrite_extents = true;
    mark_fcb_dirty(fcb);

end:
    free_fcb(fcb);

    return Status;
}

// Brings back what was made safe after the last full save. Called at mount, with nothing else running.
NTSTATUS replay_log(_Requires_exclusive_lock_held_(_Curr_->tree_lock) device_extension* Vcb, uint64_t log_root, uint8_t level, PIRP Irp) {
    NTSTATUS Status;
    LIST_ENTRY trees;
    log_tree top;
    log_pos pos = { 0, 0 };
    struct btrfs_item* item;
    ULONG files = 0;

    InitializeListHead(&trees);
    RtlZeroMemory(&top, sizeof(top));

    // The generation in memory is already one more than on the disk, and the log has that one.
    Status = read_log_tree(Vcb, &top, log_root, Vcb->superblock.generation, level, true, Irp);
    if (!NT_SUCCESS(Status))
        goto end;

    for (; (item = log_item(&top, &pos)); pos.slot++) {
        struct btrfs_root_item* ri = log_item_data(&top, &pos);
        log_tree* t;

        if (item->key.objectid != TREE_LOG_OBJECTID || item->key.type != BTRFS_ROOT_ITEM_KEY || item->size < offsetof(struct btrfs_root_item, generation_v2))
            continue;

        t = ExAllocatePoolWithTag(PagedPool, sizeof(log_tree), ALLOC_TAG);
        if (!t) {
            Status = STATUS_INSUFFICIENT_RESOURCES;
            goto end;
        }

        RtlZeroMemory(t, sizeof(log_tree));
        t->root_id = item->key.offset;
        InsertTailList(&trees, &t->list_entry);

        for (LIST_ENTRY* le = Vcb->roots.Flink; le != &Vcb->roots; le = le->Flink) {
            root* r = CONTAINING_RECORD(le, root, list_entry);

            if (r->id == t->root_id)
                t->root = r;
        }

        Status = read_log_tree(Vcb, t, ri->bytenr, ri->generation, ri->level, true, Irp);
        if (!NT_SUCCESS(Status))
            goto end;

        Status = can_replay(Vcb, t, Irp);
        if (!NT_SUCCESS(Status))
            goto end;
    }

    // The log has to survive until everything in it is saved, in case the power fails again now.
    Status = keep_space_of_log(Vcb);
    if (!NT_SUCCESS(Status))
        goto end;

    for (LIST_ENTRY* le = trees.Flink; le != &trees; le = le->Flink) {
        log_tree* t = CONTAINING_RECORD(le, log_tree, list_entry);

        for (pos.leaf = pos.slot = 0; (item = log_item(t, &pos)); pos.slot++) {
            if (item->key.type != BTRFS_INODE_ITEM_KEY)
                continue;

            Status = replay_file(Vcb, t, pos, Irp);
            if (!NT_SUCCESS(Status))
                goto end;

            files++;
        }
    }

end:
    if (!NT_SUCCESS(Status))
        ERR("the log could not be read back (%08lx)\n", Status);

    WARN("%lu files came back from the log\n", files);

    while (!IsListEmpty(&trees)) {
        free_log_tree(CONTAINING_RECORD(RemoveHeadList(&trees), log_tree, list_entry));
    }

    for (ULONG i = 0; i < top.count; i++) {
        ExFreePool(top.leaves[i].data);
    }

    if (top.leaves)
        ExFreePool(top.leaves);

    return Status;
}

// SPDX-License-Identifier: LGPL-3.0-or-later
