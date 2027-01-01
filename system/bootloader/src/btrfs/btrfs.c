/* Copyright (c) Mark Harmstone 2020
 *
 * This file is part of btrfs-efi.
 *
 * btrfs-efi is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Lesser General Public Licence as published by
 * the Free Software Foundation, either version 3 of the Licence, or
 * (at your option) any later version.
 *
 * btrfs-efi is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Lesser General Public Licence for more details.
 *
 * You should have received a copy of the GNU Lesser General Public Licence
 * along with btrfs-efi.  If not, see <http://www.gnu.org/licenses/>. */

#include <efibind.h>
#include <efidef.h>
#include <efilink.h>
#include <stdbool.h>
#include <string.h>
#include "misc.h"
#include "quibbleproto.h"
#include "btrfs.h"
#include "check.h"
#include "owner.h"

#define Z_SOLO
#define ZLIB_INTERNAL

#include "zlib/zlib.h"
#include "zlib/inftrees.h"
#include "zlib/inflate.h"

#define ZSTD_STATIC_LINKING_ONLY

#include "zstd/zstd.h"

#define NTACL_HASH 0x45922146 // of "security.NTACL"

#define __S_IFDIR 0040000

#define MAX_COMPRESSED_EXTENT 0x1000000 // far above the 128 KB that Linux and Windows write
#define MAX_FOLDER_DEPTH 0x1000

EFI_SYSTEM_TABLE* systable;
EFI_BOOT_SERVICES* bs;
EFI_QUIBBLE_INFO_PROTOCOL* info_proto = NULL;

EFI_DRIVER_BINDING_PROTOCOL drvbind;

typedef struct {
    uint64_t address;
    LIST_ENTRY list_entry;
    CHUNK_ITEM chunk_item;
} chunk;

typedef struct {
    void* data; // one tree block per level, then the positions
    KEY* key;
    void* item;
    uint16_t itemlen;
    uint16_t* positions;
} traverse_ptr;

typedef struct {
    LIST_ENTRY list_entry;
    uint64_t id;
    ROOT_ITEM root_item;
    void* top_tree;
} root;

typedef struct {
    EFI_SIMPLE_FILE_SYSTEM_PROTOCOL proto;
    EFI_QUIBBLE_PROTOCOL quibble_proto;
    EFI_OPEN_SUBVOL_PROTOCOL open_subvol_proto;
    EFI_LIST_SUBVOLS_PROTOCOL list_subvols_proto;
    superblock* sb;
    EFI_HANDLE controller;
    EFI_BLOCK_IO_PROTOCOL* block;
    EFI_DISK_IO_PROTOCOL* disk_io;
    bool chunks_loaded;
    LIST_ENTRY chunks;
    LIST_ENTRY roots;
    root* root_root;
    root* chunk_root;
    LIST_ENTRY list_entry;
    root* fsroot;
    root* shown_root; // what OpenVolume shows, NULL for fsroot
    bool told_damage;
    traverse_ptr csums; // the last item used of the checksum tree, or no data
    EFI_WATCH_FILE_PROTOCOL watch_file_proto;
    const CHAR16* watch_name;
    EFI_WATCH_FILE_CALLBACK watch_callback;
} volume;

typedef struct {
    EFI_FILE_PROTOCOL proto;
    root* r;
    uint64_t inode;
    volume* vol;
    bool inode_loaded;
    INODE_ITEM inode_item;
    uint64_t position;
    LIST_ENTRY* dir_position;
    WCHAR* name;
    LIST_ENTRY extents;
    LIST_ENTRY children;
    bool children_found;
    bool may_write;
} inode;

typedef struct {
    LIST_ENTRY list_entry;
    DIR_ITEM dir_item;
} inode_child;

typedef struct {
    LIST_ENTRY list_entry;
    uint64_t offset;
    uint16_t size;
    EXTENT_DATA extent_data;
} extent;

typedef struct {
    LIST_ENTRY list_entry;
    char name[1];
} path_segment;

static void* zstd_malloc(void* opaque, size_t size);
static void zstd_free(void* opaque, void* address);

static const ZSTD_customMem zstd_mem = { .customAlloc = zstd_malloc, .customFree = zstd_free, .opaque = NULL };

#define UNUSED(x) (void)(x)
#define sector_align(n, a) ((n)&((a)-1)?(((n)+(a))&~((a)-1)):(n))

#define COMPAT_FLAGS (BTRFS_INCOMPAT_FLAGS_MIXED_BACKREF | BTRFS_INCOMPAT_FLAGS_DEFAULT_SUBVOL | \
                     BTRFS_INCOMPAT_FLAGS_MIXED_GROUPS | BTRFS_INCOMPAT_FLAGS_COMPRESS_LZO | \
                     BTRFS_INCOMPAT_FLAGS_COMPRESS_ZSTD | BTRFS_INCOMPAT_FLAGS_BIG_METADATA | \
                     BTRFS_INCOMPAT_FLAGS_EXTENDED_IREF | BTRFS_INCOMPAT_FLAGS_SKINNY_METADATA | \
                     BTRFS_INCOMPAT_FLAGS_NO_HOLES | BTRFS_INCOMPAT_FLAGS_METADATA_UUID)
// FIXME - RAID56
// FIXME - RAID1C34

__inline static void populate_file_handle(EFI_FILE_PROTOCOL* h);
static EFI_STATUS load_inode(inode* ino);

EFI_STATUS lzo_decompress(uint8_t* inbuf, uint32_t inlen, uint8_t* outbuf, uint32_t outlen, uint32_t inpageoff);

LIST_ENTRY volumes;

void do_print(const char* s) {
    if (info_proto)
        info_proto->Print(s);
}

void do_print_error(const char* func, EFI_STATUS Status) {
    char s[255], *p;

    p = stpcpy(s, func);
    p = stpcpy(p, " returned ");
    p = stpcpy(p, error_string(Status));
    p = stpcpy(p, "\n");

    do_print(s);
}

static EFI_STATUS drv_supported(EFI_DRIVER_BINDING_PROTOCOL* This, EFI_HANDLE ControllerHandle,
                                EFI_DEVICE_PATH_PROTOCOL* RemainingDevicePath) {
    EFI_STATUS Status;
    EFI_DISK_IO_PROTOCOL* disk_io;
    EFI_GUID guid_disk = EFI_DISK_IO_PROTOCOL_GUID;
    EFI_GUID guid_block = EFI_BLOCK_IO_PROTOCOL_GUID;

    UNUSED(RemainingDevicePath);

    Status = bs->OpenProtocol(ControllerHandle, &guid_disk, (void**)&disk_io, This->DriverBindingHandle,
                              ControllerHandle, EFI_OPEN_PROTOCOL_BY_DRIVER);

    if (EFI_ERROR(Status))
        return Status;

    bs->CloseProtocol(ControllerHandle, &guid_disk, This->DriverBindingHandle, ControllerHandle);

    return bs->OpenProtocol(ControllerHandle, &guid_block, NULL, This->DriverBindingHandle,
                            ControllerHandle, EFI_OPEN_PROTOCOL_TEST_PROTOCOL);
}

static EFI_STATUS bootstrap_roots(volume* vol) {
    EFI_STATUS Status;
    root* r;

    InitializeListHead(&vol->roots);

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(root), (void**)&r);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    memset(r, 0, sizeof(root));

    r->id = BTRFS_ROOT_ROOT;
    r->root_item.block_number = vol->sb->root_tree_addr;
    r->root_item.root_level = vol->sb->root_level;
    r->root_item.generation = vol->sb->generation;

    vol->root_root = r;

    InsertTailList(&vol->roots, &r->list_entry);

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(root), (void**)&r);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    memset(r, 0, sizeof(root));

    r->id = BTRFS_ROOT_CHUNK;
    r->root_item.block_number = vol->sb->chunk_tree_addr;
    r->root_item.root_level = vol->sb->chunk_root_level;
    r->root_item.generation = vol->sb->chunk_root_generation;

    vol->chunk_root = r;

    InsertTailList(&vol->roots, &r->list_entry);

    return EFI_SUCCESS;
}

// Firmware may refuse or damage a buffer that is not aligned to IoAlign, so such a buffer goes through an aligned copy.
static EFI_STATUS block_io(volume* vol, bool write, EFI_LBA lba, uint32_t size, void* data) {
    EFI_BLOCK_IO_PROTOCOL* block = vol->block;
    uint32_t align = block->Media->IoAlign;
    EFI_STATUS Status;
    EFI_PHYSICAL_ADDRESS addr;
    UINTN pages;
    uint8_t* bounce;

    if (align <= 1 || !((uintptr_t)data & (align - 1))) {
        if (write)
            return block->WriteBlocks(block, block->Media->MediaId, lba, size, data);

        return block->ReadBlocks(block, block->Media->MediaId, lba, size, data);
    }

    pages = EFI_SIZE_TO_PAGES((UINTN)size + align);

    Status = bs->AllocatePages(AllocateAnyPages, EfiBootServicesData, pages, &addr);
    if (EFI_ERROR(Status))
        return Status;

    bounce = (uint8_t*)(((uintptr_t)addr + align - 1) & ~(uintptr_t)(align - 1));

    if (write) {
        memcpy(bounce, data, size);
        Status = block->WriteBlocks(block, block->Media->MediaId, lba, size, bounce);
    } else {
        Status = block->ReadBlocks(block, block->Media->MediaId, lba, size, bounce);
        if (!EFI_ERROR(Status))
            memcpy(data, bounce, size);
    }

    bs->FreePages(addr, pages);

    return Status;
}

static EFI_STATUS find_chunk(volume* vol, uint64_t address, uint32_t size, chunk** out) {
    LIST_ENTRY* le;
    chunk* c = NULL;

    le = vol->chunks.Flink;
    while (le != &vol->chunks) {
        chunk* c2 = _CR(le, chunk, list_entry);

        if (address >= c2->address && address - c2->address < c2->chunk_item.size &&
            size <= c2->chunk_item.size - (address - c2->address)) {
            c = c2;
            break;
        } else if (c2->address > address)
            break;

        le = le->Flink;
    }

    if (!c) {
        char s[100], *p;

        p = stpcpy(s, "Could not find chunk for address ");
        p = hex_to_str(p, address);
        p = stpcpy(p, ".\n");

        do_print(s);

        return EFI_INVALID_PARAMETER;
    }

    // FIXME - support RAID

    if (c->chunk_item.type & BLOCK_FLAG_RAID0) {
        do_print("FIXME - support RAID0.\n");
        return EFI_INVALID_PARAMETER;
    } else if (c->chunk_item.type & BLOCK_FLAG_RAID10) {
        do_print("FIXME - support RAID10.\n");
        return EFI_INVALID_PARAMETER;
    } else if (c->chunk_item.type & BLOCK_FLAG_RAID5) {
        do_print("FIXME - support RAID5.\n");
        return EFI_INVALID_PARAMETER;
    } else if (c->chunk_item.type & BLOCK_FLAG_RAID6) {
        do_print("FIXME - support RAID6.\n");
        return EFI_INVALID_PARAMETER;
    }

    *out = c;

    return EFI_SUCCESS;
}

static EFI_STATUS write_data(volume* vol, uint64_t address, uint32_t size, void* data) {
    EFI_STATUS Status;
    chunk* c;
    CHUNK_ITEM_STRIPE* stripes;

    Status = find_chunk(vol, address, size, &c);
    if (EFI_ERROR(Status))
        return Status;

    stripes = (CHUNK_ITEM_STRIPE*)(&c->chunk_item + 1);

    // Every copy has to get the new data, and the ones on other devices are out of reach.
    for (unsigned int i = 0; i < c->chunk_item.num_stripes; i++) {
        if (stripes[i].dev_id != vol->sb->dev_item.dev_id)
            return EFI_UNSUPPORTED;
    }

    for (unsigned int i = 0; i < c->chunk_item.num_stripes; i++) {
        Status = block_io(vol, true, (stripes[i].offset + address - c->address) / vol->block->Media->BlockSize,
                          size, data);
        if (EFI_ERROR(Status)) {
            do_print_error("WriteBlocks", Status);
            return Status;
        }
    }

    return EFI_SUCCESS;
}

typedef bool (*copy_check)(volume* vol, const void* data, const void* expected);

// Gives the first copy that can be read and that passes the check. Without a check, the first that can be read.
static EFI_STATUS read_copy(volume* vol, uint64_t address, uint32_t size, void* data, copy_check check,
                            const void* expected) {
    EFI_STATUS Status;
    chunk* c;
    CHUNK_ITEM_STRIPE* stripes;

    Status = find_chunk(vol, address, size, &c);
    if (EFI_ERROR(Status))
        return Status;

    stripes = (CHUNK_ITEM_STRIPE*)(&c->chunk_item + 1);

    for (unsigned int i = 0; i < c->chunk_item.num_stripes; i++) {
        // FIXME - support other devices
        if (stripes[i].dev_id != vol->sb->dev_item.dev_id)
            continue;

        Status = block_io(vol, false, (stripes[i].offset + address - c->address) / vol->block->Media->BlockSize,
                          size, data);
        if (EFI_ERROR(Status)) {
            do_print_error("ReadBlocks", Status);
            continue;
        }

        if (!check || check(vol, data, expected))
            return EFI_SUCCESS;

        // Once is enough: a bad disk can have thousands of them.
        if (!vol->told_damage)
            do_print("This disk has damaged places. A good copy is used where there is one.\n");

        vol->told_damage = true;
    }

    {
        char s[100], *p;

        p = stpcpy(s, "No good copy of address ");
        p = hex_to_str(p, address);
        p = stpcpy(p, ".\n");

        do_print(s);
    }

    return EFI_VOLUME_CORRUPTED;
}

static bool check_tree_block(volume* vol, const void* data, const void* expected) {
    return tree_block_ok(vol->sb, data, expected);
}

static EFI_STATUS read_tree(volume* vol, const tree_block_info* info, void* data) {
    return read_copy(vol, info->address, vol->sb->leaf_size, data, check_tree_block, info);
}

static bool check_sector(volume* vol, const void* data, const void* expected) {
    return sector_csum(vol->sb, data) == *(const uint32_t*)expected;
}

static EFI_STATUS find_csum(volume* vol, uint64_t address, uint32_t* csum);

// Reads whole sectors of file data, and checks each one.
static EFI_STATUS read_sectors(volume* vol, uint64_t address, uint32_t size, uint8_t* data) {
    EFI_STATUS Status;
    uint32_t sector_size = vol->sb->sector_size;
    bool read;

    // An unreadable sector fails the whole range, and then each sector is read alone below.
    Status = read_copy(vol, address, size, data, NULL, NULL);
    read = !EFI_ERROR(Status);

    for (uint32_t i = 0; i < size; i += sector_size) {
        uint32_t csum;
        copy_check check = check_sector;

        Status = find_csum(vol, address + i, &csum);
        if (Status == EFI_NOT_FOUND) // the file has no checksum here
            check = NULL;
        else if (EFI_ERROR(Status))
            return Status;

        if (read && (!check || check_sector(vol, data + i, &csum)))
            continue;

        Status = read_copy(vol, address + i, sector_size, data + i, check, &csum);
        if (EFI_ERROR(Status))
            return Status;
    }

    return EFI_SUCCESS;
}

// Reads or writes file data that is stored as it is, at any offset and length.
static EFI_STATUS io_range(volume* vol, bool write, bool has_csums, uint64_t address, uint64_t len, uint8_t* buf) {
    EFI_STATUS Status;
    uint32_t block_size = has_csums ? vol->sb->sector_size : vol->block->Media->BlockSize;

    while (len > 0) {
        uint32_t head = address & (block_size - 1);
        uint32_t n;

        if (head == 0 && len >= block_size) {
            n = len > 0x1000000 ? 0x1000000 : (uint32_t)(len & ~(uint64_t)(block_size - 1));

            if (write)
                Status = write_data(vol, address, n, buf);
            else if (has_csums)
                Status = read_sectors(vol, address, n, buf);
            else
                Status = read_copy(vol, address, n, buf, NULL, NULL);

            if (EFI_ERROR(Status))
                return Status;
        } else {
            uint8_t* tmp;

            n = block_size - head;
            if (n > len)
                n = (uint32_t)len;

            Status = bs->AllocatePool(EfiBootServicesData, block_size, (void**)&tmp);
            if (EFI_ERROR(Status))
                return Status;

            if (has_csums)
                Status = read_sectors(vol, address - head, block_size, tmp);
            else
                Status = read_copy(vol, address - head, block_size, tmp, NULL, NULL);

            if (!EFI_ERROR(Status)) {
                if (write) {
                    memcpy(tmp + head, buf, n);
                    Status = write_data(vol, address - head, block_size, tmp);
                } else
                    memcpy(buf, tmp + head, n);
            }

            bs->FreePool(tmp);

            if (EFI_ERROR(Status))
                return Status;
        }

        address += n;
        buf += n;
        len -= n;
    }

    return EFI_SUCCESS;
}

static int keycmp(KEY* key1, KEY* key2) {
    if (key1->obj_id < key2->obj_id)
        return -1;

    if (key1->obj_id > key2->obj_id)
        return 1;

    if (key1->obj_type < key2->obj_type)
        return -1;

    if (key1->obj_type > key2->obj_type)
        return 1;

    if (key1->offset < key2->offset)
        return -1;

    if (key1->offset > key2->offset)
        return 1;

    return 0;
}

static void free_traverse_ptr(traverse_ptr* tp) {
    bs->FreePool(tp->data);
    tp->data = NULL;
}

static tree_header* tree_at(volume* vol, traverse_ptr* tp, unsigned int depth) {
    return (tree_header*)((uint8_t*)tp->data + (depth * vol->sb->leaf_size));
}

static void use_leaf_item(volume* vol, traverse_ptr* tp, unsigned int depth) {
    leaf_node* nodes = (leaf_node*)(tree_at(vol, tp, depth) + 1);
    leaf_node* node = &nodes[tp->positions[depth]];

    tp->key = &node->key;
    tp->item = (uint8_t*)nodes + node->offset;
    tp->itemlen = node->size;
}

// Reads the block that the current position of the level above points to.
static EFI_STATUS read_child(volume* vol, traverse_ptr* tp, unsigned int depth) {
    tree_header* parent = tree_at(vol, tp, depth - 1);
    internal_node* node = (internal_node*)(parent + 1) + tp->positions[depth - 1];
    tree_block_info info = { .address = node->address, .generation = node->generation, .level = parent->level - 1 };

    return read_tree(vol, &info, tree_at(vol, tp, depth));
}

static EFI_STATUS read_top_tree(volume* vol, root* r) {
    EFI_STATUS Status;
    tree_block_info info = { .address = r->root_item.block_number, .generation = r->root_item.generation,
                             .level = r->root_item.root_level, .is_root = true };
    void* data;

    Status = bs->AllocatePool(EfiBootServicesData, vol->sb->leaf_size, &data);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    Status = read_tree(vol, &info, data);
    if (EFI_ERROR(Status)) {
        do_print_error("read_tree", Status);
        bs->FreePool(data);
        return Status;
    }

    r->top_tree = data;

    return EFI_SUCCESS;
}

// Finds the last item that is not after searchkey, or the first item of the tree when all are after it.
static EFI_STATUS find_item(volume* vol, root* r, traverse_ptr* tp, KEY* searchkey) {
    EFI_STATUS Status;
    unsigned int levels = r->root_item.root_level + 1;

    if (levels > MAX_TREE_LEVEL + 1)
        return EFI_VOLUME_CORRUPTED;

    if (!r->top_tree) {
        Status = read_top_tree(vol, r);
        if (EFI_ERROR(Status))
            return Status;
    }

    if (((tree_header*)r->top_tree)->num_items == 0)
        return EFI_NOT_FOUND;

    Status = bs->AllocatePool(EfiBootServicesData, levels * (vol->sb->leaf_size + sizeof(uint16_t)), &tp->data);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    tp->positions = (uint16_t*)tree_at(vol, tp, levels);

    memcpy(tp->data, r->top_tree, vol->sb->leaf_size);

    for (unsigned int i = 0; i < levels; i++) {
        tree_header* tree;
        uint8_t* nodes;
        size_t node_size;
        uint32_t first = 0, after;

        if (i != 0) {
            Status = read_child(vol, tp, i);
            if (EFI_ERROR(Status)) {
                do_print_error("read_tree", Status);
                free_traverse_ptr(tp);
                return Status;
            }
        }

        tree = tree_at(vol, tp, i);
        nodes = (uint8_t*)(tree + 1);
        node_size = tree->level == 0 ? sizeof(leaf_node) : sizeof(internal_node);
        after = tree->num_items;

        // both kinds of node start with their key
        while (after - first > 1) {
            uint32_t middle = first + ((after - first) / 2);

            if (keycmp(searchkey, (KEY*)(nodes + (middle * node_size))) < 0)
                after = middle;
            else
                first = middle;
        }

        tp->positions[i] = (uint16_t)first;
    }

    use_leaf_item(vol, tp, levels - 1);

    return EFI_SUCCESS;
}

static EFI_STATUS next_item(volume* vol, traverse_ptr* tp) {
    uint8_t level = ((tree_header*)tp->data)->level;

    tp->positions[level]++;

    for (int i = level; i >= 0; i--) {
        if (tp->positions[i] >= tree_at(vol, tp, i)->num_items) {
            if (i == 0)
                return EFI_NOT_FOUND;

            tp->positions[i-1]++;
            continue;
        }

        for (unsigned int j = i + 1; j <= level; j++) {
            EFI_STATUS Status = read_child(vol, tp, j);

            if (EFI_ERROR(Status)) {
                do_print_error("read_tree", Status);
                return Status;
            }

            tp->positions[j] = 0;
        }

        break;
    }

    use_leaf_item(vol, tp, level);

    return EFI_SUCCESS;
}

static bool csums_cover(volume* vol, uint64_t address) {
    traverse_ptr* tp = &vol->csums;

    return tp->data && tp->key->obj_id == EXTENT_CSUM_ID && tp->key->obj_type == TYPE_EXTENT_CSUM &&
           address >= tp->key->offset &&
           (address - tp->key->offset) / vol->sb->sector_size < tp->itemlen / sizeof(uint32_t);
}

static EFI_STATUS find_csum(volume* vol, uint64_t address, uint32_t* csum) {
    traverse_ptr* tp = &vol->csums;

    // One item covers up to 16 MB, so the last one is nearly always the right one.
    if (!csums_cover(vol, address)) {
        KEY searchkey = { .obj_id = EXTENT_CSUM_ID, .obj_type = TYPE_EXTENT_CSUM, .offset = address };
        root* r = NULL;

        if (tp->data)
            free_traverse_ptr(tp);

        if (vol->sb->csum_type != CSUM_TYPE_CRC32C)
            return EFI_NOT_FOUND;

        for (LIST_ENTRY* le = vol->roots.Flink; le != &vol->roots; le = le->Flink) {
            root* r2 = _CR(le, root, list_entry);

            if (r2->id == BTRFS_ROOT_CHECKSUM)
                r = r2;
        }

        if (!r)
            return EFI_NOT_FOUND;

        EFI_STATUS Status = find_item(vol, r, tp, &searchkey);
        if (EFI_ERROR(Status))
            return Status;

        if (!csums_cover(vol, address))
            return EFI_NOT_FOUND;
    }

    memcpy(csum, (uint8_t*)tp->item + ((address - tp->key->offset) / vol->sb->sector_size * sizeof(uint32_t)),
           sizeof(uint32_t));

    return EFI_SUCCESS;
}

static EFI_STATUS load_roots(volume* vol) {
    EFI_STATUS Status;
    traverse_ptr tp;
    KEY searchkey;

    searchkey.obj_id = 0;
    searchkey.obj_type = 0;
    searchkey.offset = 0;

    Status = find_item(vol, vol->root_root, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    do {
        if (tp.key->obj_type == TYPE_ROOT_ITEM && tp.itemlen >= sizeof(ROOT_ITEM)) {
            root* r;

            Status = bs->AllocatePool(EfiBootServicesData, sizeof(root), (void**)&r);
            if (EFI_ERROR(Status)) {
                do_print_error("AllocatePool", Status);
                return Status;
            }

            memset(r, 0, sizeof(root));

            r->id = tp.key->obj_id;
            memcpy(&r->root_item, tp.item, sizeof(ROOT_ITEM));

            if (r->id > _CR(vol->roots.Blink, root, list_entry)->id) {
                InsertTailList(&vol->roots, &r->list_entry);
            } else {
                LIST_ENTRY* le = vol->roots.Flink;
                bool inserted = false;

                while (le != &vol->roots) {
                    root* r2 = _CR(le, root, list_entry);

                    if (r2->id > r->id) {
                        InsertHeadList(r2->list_entry.Blink, &r->list_entry);
                        inserted = true;
                        break;
                    }

                    le = le->Flink;
                }

                if (!inserted)
                    InsertTailList(&vol->roots, &r->list_entry);
            }
        }

        Status = next_item(vol, &tp);
        if (Status == EFI_NOT_FOUND)
            break;
        else if (EFI_ERROR(Status)) {
            do_print_error("next_item", Status);
            free_traverse_ptr(&tp);
            return Status;
        }
    } while (true);

    free_traverse_ptr(&tp);

    return EFI_SUCCESS;
}

static EFI_STATUS find_default_subvol(volume* vol, uint64_t* subvol) {
    EFI_STATUS Status;
    KEY searchkey;
    traverse_ptr tp;
    DIR_ITEM* di;

    static const char fn[] = "default";
    static uint32_t crc32 = 0x8dbfc2d2;

    // get default subvol

    searchkey.obj_id = vol->sb->root_dir_objectid;
    searchkey.obj_type = TYPE_DIR_ITEM;
    searchkey.offset = crc32;

    Status = find_item(vol, vol->root_root, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    if (keycmp(tp.key, &searchkey)) {
        char s[100], *p;

        p = stpcpy(s, "Could not find (");
        p = hex_to_str(p, searchkey.obj_id);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.obj_type);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.offset);
        p = stpcpy(p, ") in root tree.\n");

        do_print(s);

        Status = EFI_NOT_FOUND;
        goto end;
    }

    if (tp.itemlen < sizeof(DIR_ITEM)) {
        char s[100], *p;

        p = stpcpy(s, "(");
        p = hex_to_str(p, searchkey.obj_id);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.obj_type);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.offset);
        p = stpcpy(p, ") was ");
        p = dec_to_str(p, tp.itemlen);
        p = stpcpy(p, " bytes, expected at least ");
        p = dec_to_str(p, sizeof(DIR_ITEM));
        p = stpcpy(p, ".\n");

        do_print(s);

        Status = EFI_NOT_FOUND;
        goto end;
    }

    di = (DIR_ITEM*)tp.item;

    if (tp.itemlen < offsetof(DIR_ITEM, name[0]) + di->n) {
        char s[100], *p;

        p = stpcpy(s, "(");
        p = hex_to_str(p, searchkey.obj_id);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.obj_type);
        p = stpcpy(p, ",");
        p = hex_to_str(p, searchkey.offset);
        p = stpcpy(p, ") was ");
        p = dec_to_str(p, tp.itemlen);
        p = stpcpy(p, " bytes, expected ");
        p = dec_to_str(p, offsetof(DIR_ITEM, name[0]) + di->n);
        p = stpcpy(p, ".\n");

        do_print(s);

        Status = EFI_NOT_FOUND;
        goto end;
    }

    if (di->n != sizeof(fn) - 1 || memcmp(di->name, fn, di->n)) {
        do_print("root DIR_ITEM had same CRC32, but was not \"default\"\n");

        Status = EFI_NOT_FOUND;
        goto end;
    }

    if (di->key.obj_type != TYPE_ROOT_ITEM) {
        char s[100], *p;

        p = stpcpy(s, "default root has key (");
        p = hex_to_str(p, di->key.obj_id);
        p = stpcpy(p, ",");
        p = hex_to_str(p, di->key.obj_type);
        p = stpcpy(p, ",");
        p = hex_to_str(p, di->key.offset);
        p = stpcpy(p, "), expected subvolume\r\n");

        do_print(s);

        Status = EFI_NOT_FOUND;
        goto end;
    }

    *subvol = di->key.obj_id;

    Status = EFI_SUCCESS;

end:
    free_traverse_ptr(&tp);

    return Status;
}

static EFI_STATUS load_chunks(volume* vol) {
    EFI_STATUS Status;
    uint8_t* data;
    uint32_t n = vol->sb->n;
    KEY searchkey;
    traverse_ptr tp;
    LIST_ENTRY chunks2;
    LIST_ENTRY* le;
    uint64_t subvol_no = BTRFS_ROOT_FSTREE;

    InitializeListHead(&vol->chunks);

    // load bootstrapped chunks

    data = (uint8_t*)vol->sb->sys_chunk_array;

    while (n >= sizeof(KEY) + sizeof(CHUNK_ITEM) + sizeof(CHUNK_ITEM_STRIPE)) {
        KEY* key = (KEY*)data;
        CHUNK_ITEM* ci;
        chunk* c;

        if (key->obj_type != TYPE_CHUNK_ITEM)
            break;

        n -= sizeof(KEY);
        data += sizeof(KEY);

        ci = (CHUNK_ITEM*)data;

        if (n < sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE)))
            break;

        Status = bs->AllocatePool(EfiBootServicesData,
                                  offsetof(chunk, chunk_item) + sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE)),
                                  (void**)&c);
        if (EFI_ERROR(Status)) {
            do_print_error("AllocatePool", Status);
            return Status;
        }

        c->address = key->offset;
        memcpy(&c->chunk_item, data, sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE)));
        InsertTailList(&vol->chunks, &c->list_entry);

        data += sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE));
        n -= sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE));
    }

    Status = bootstrap_roots(vol);
    if (EFI_ERROR(Status)) {
        do_print_error("bootstrap_roots", Status);
        return Status;
    }

    InitializeListHead(&chunks2);

    searchkey.obj_id = 0;
    searchkey.obj_type = 0;
    searchkey.offset = 0;

    Status = find_item(vol, vol->chunk_root, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    do {
        if (tp.key->obj_type == TYPE_CHUNK_ITEM && tp.itemlen >= sizeof(CHUNK_ITEM)) {
            chunk* c;
            CHUNK_ITEM* ci;

            ci = (CHUNK_ITEM*)tp.item;

            if (tp.itemlen >= sizeof(CHUNK_ITEM) + (ci->num_stripes * sizeof(CHUNK_ITEM_STRIPE))) {
                Status = bs->AllocatePool(EfiBootServicesData, offsetof(chunk, chunk_item) + tp.itemlen, (void**)&c);
                if (EFI_ERROR(Status)) {
                    do_print_error("AllocatePool", Status);
                    return Status;
                }

                c->address = tp.key->offset;
                memcpy(&c->chunk_item, tp.item, tp.itemlen);
                InsertTailList(&chunks2, &c->list_entry);
            }
        }

        Status = next_item(vol, &tp);
        if (Status == EFI_NOT_FOUND)
            break;
        else if (EFI_ERROR(Status)) {
            do_print_error("next_item", Status);
            free_traverse_ptr(&tp);
            return Status;
        }
    } while (true);

    free_traverse_ptr(&tp);

    if (IsListEmpty(&chunks2)) {
        do_print("The disk has no chunks.\n");
        return EFI_VOLUME_CORRUPTED;
    }

    // replace chunks
    while (!IsListEmpty(&vol->chunks)) {
        chunk* c = _CR(vol->chunks.Flink, chunk, list_entry);

        RemoveEntryList(&c->list_entry);
        bs->FreePool(c);
    }

    vol->chunks.Flink = chunks2.Flink;
    vol->chunks.Flink->Blink = &vol->chunks;
    vol->chunks.Blink = chunks2.Blink;
    vol->chunks.Blink->Flink = &vol->chunks;

    Status = load_roots(vol);
    if (EFI_ERROR(Status)) {
        do_print_error("load_roots", Status);
        return Status;
    }

    if (vol->sb->incompat_flags & BTRFS_INCOMPAT_FLAGS_DEFAULT_SUBVOL) {
        Status = find_default_subvol(vol, &subvol_no);
        if (EFI_ERROR(Status))
            return Status;
    }

    le = vol->roots.Flink;
    while (le != &vol->roots) {
        root* r2 = _CR(le, root, list_entry);

        if (r2->id == subvol_no) {
            vol->fsroot = r2;
            break;
        }

        le = le->Flink;
    }

    if (!vol->fsroot) {
        do_print("Could not find the default subvolume.\n");
        return EFI_VOLUME_CORRUPTED;
    }

    vol->chunks_loaded = true;

    return EFI_SUCCESS;
}

static bool name_eq_nocase(const char* a, const char* b, unsigned int len) {
    for (unsigned int i = 0; i < len; i++) {
        char c1 = a[i], c2 = b[i];

        if (c1 >= 'A' && c1 <= 'Z')
            c1 += 'a' - 'A';

        if (c2 >= 'A' && c2 <= 'Z')
            c2 += 'a' - 'A';

        if (c1 != c2)
            return false;
    }

    return true;
}

static EFI_STATUS dir_item_target(volume* vol, root* r, DIR_ITEM* di, root** out_r, uint64_t* out_inode) {
    if (di->key.obj_type != TYPE_ROOT_ITEM) {
        *out_r = r;
        *out_inode = di->key.obj_id;
        return EFI_SUCCESS;
    }

    for (LIST_ENTRY* le = vol->roots.Flink; le != &vol->roots; le = le->Flink) {
        root* r2 = _CR(le, root, list_entry);

        if (r2->id == di->key.obj_id) {
            *out_r = r2;
            *out_inode = SUBVOL_ROOT_INODE;
            return EFI_SUCCESS;
        }
    }

    return EFI_NOT_FOUND;
}

// Windows' own loaders ask for names in any case, and the name's hash only finds the exact one.
static EFI_STATUS find_file_in_dir_nocase(volume* vol, root* r, uint64_t inode_num, const char* fn, unsigned int fnlen,
                                          root** out_r, uint64_t* out_inode) {
    EFI_STATUS Status;
    KEY searchkey;
    traverse_ptr tp;

    searchkey.obj_id = inode_num;
    searchkey.obj_type = TYPE_DIR_INDEX;
    searchkey.offset = 0;

    Status = find_item(vol, r, &tp, &searchkey);
    if (EFI_ERROR(Status))
        return Status;

    while (tp.key->obj_id < inode_num || (tp.key->obj_id == inode_num && tp.key->obj_type < TYPE_DIR_INDEX)) {
        Status = next_item(vol, &tp);
        if (EFI_ERROR(Status)) {
            free_traverse_ptr(&tp);
            return Status;
        }
    }

    while (tp.key->obj_id == inode_num && tp.key->obj_type == TYPE_DIR_INDEX) {
        DIR_ITEM* di = (DIR_ITEM*)tp.item;

        if (tp.itemlen >= sizeof(DIR_ITEM) && tp.itemlen >= offsetof(DIR_ITEM, name[0]) + di->m + di->n &&
            di->n == fnlen && name_eq_nocase(fn, di->name, fnlen)) {
            Status = dir_item_target(vol, r, di, out_r, out_inode);
            free_traverse_ptr(&tp);
            return Status;
        }

        Status = next_item(vol, &tp);
        if (EFI_ERROR(Status))
            break;
    }

    free_traverse_ptr(&tp);

    return EFI_NOT_FOUND;
}

static EFI_STATUS find_file_in_dir(volume* vol, root* r, uint64_t inode_num, WCHAR* name, unsigned int name_len,
                                   root** out_r, uint64_t* out_inode) {
    EFI_STATUS Status;
    unsigned int fnlen;
    char* fn;
    uint32_t hash;
    KEY searchkey;
    traverse_ptr tp;
    DIR_ITEM* di;
    unsigned int len;

    // convert name from UTF-16 to UTF-8

    Status = utf16_to_utf8(NULL, 0, &fnlen, name, name_len * sizeof(WCHAR));
    if (EFI_ERROR(Status)) {
        do_print_error("utf16_to_utf8", Status);
        return Status;
    }

    Status = bs->AllocatePool(EfiBootServicesData, fnlen, (void**)&fn);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    Status = utf16_to_utf8(fn, fnlen, &fnlen, name, name_len * sizeof(WCHAR));
    if (EFI_ERROR(Status)) {
        do_print_error("utf16_to_utf8", Status);
        bs->FreePool(fn);
        return Status;
    }

    // get CRC32 hash of name

    hash = calc_crc32c(0xfffffffe, (uint8_t*)fn, fnlen);

    // lookup DIR_ITEM of hash

    searchkey.obj_id = inode_num;
    searchkey.obj_type = TYPE_DIR_ITEM;
    searchkey.offset = hash;

    Status = find_item(vol, r, &tp, &searchkey);
    if (Status == EFI_NOT_FOUND) {
        Status = find_file_in_dir_nocase(vol, r, inode_num, fn, fnlen, out_r, out_inode);
        bs->FreePool(fn);
        return Status;
    } else if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        bs->FreePool(fn);
        return Status;
    }

    if (keycmp(tp.key, &searchkey)) {
        free_traverse_ptr(&tp);
        Status = find_file_in_dir_nocase(vol, r, inode_num, fn, fnlen, out_r, out_inode);
        bs->FreePool(fn);
        return Status;
    }

    di = (DIR_ITEM*)tp.item;
    len = tp.itemlen;

    while (len >= sizeof(DIR_ITEM) && len >= offsetof(DIR_ITEM, name[0]) + di->m + di->n) {
        if (di->n == fnlen && !memcmp(fn, di->name, fnlen)) {
            if (di->key.obj_type == TYPE_ROOT_ITEM) {
                LIST_ENTRY* le = vol->roots.Flink;

                *out_r = NULL;
                *out_inode = SUBVOL_ROOT_INODE;

                while (le != &vol->roots) {
                    root* r = _CR(le, root, list_entry);

                    if (r->id == di->key.obj_id)
                        *out_r = r;
                    else if (r->id > di->key.obj_id)
                        break;

                    le = le->Flink;
                }

                if (!*out_r) {
                    char s[100], *p;

                    p = stpcpy(s, "Could not find subvol ");
                    p = hex_to_str(p, di->key.obj_id);
                    p = stpcpy(p, ".\n");

                    do_print(s);

                    bs->FreePool(fn);
                    free_traverse_ptr(&tp);

                    return EFI_NOT_FOUND;
                }
            } else {
                *out_r = r;
                *out_inode = di->key.obj_id;
            }

            bs->FreePool(fn);
            free_traverse_ptr(&tp);
            return EFI_SUCCESS;
        }

        len -= offsetof(DIR_ITEM, name[0]) + di->m + di->n;
        di = (DIR_ITEM*)((uint8_t*)di + offsetof(DIR_ITEM, name[0]) + di->m + di->n);
    }

    free_traverse_ptr(&tp);

    Status = find_file_in_dir_nocase(vol, r, inode_num, fn, fnlen, out_r, out_inode);

    bs->FreePool(fn);

    return Status;
}

static EFI_STATUS find_file_in_dir_cached(volume* vol, inode* ino, WCHAR* name, unsigned int name_len,
                                          root** out_r, uint64_t* out_inode) {
    EFI_STATUS Status;
    unsigned int fnlen;
    char* fn;
    LIST_ENTRY* le;

    // convert name from UTF-16 to UTF-8

    Status = utf16_to_utf8(NULL, 0, &fnlen, name, name_len * sizeof(WCHAR));
    if (EFI_ERROR(Status)) {
        do_print_error("utf16_to_utf8", Status);
        return Status;
    }

    Status = bs->AllocatePool(EfiBootServicesData, fnlen, (void**)&fn);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    Status = utf16_to_utf8(fn, fnlen, &fnlen, name, name_len * sizeof(WCHAR));
    if (EFI_ERROR(Status)) {
        do_print_error("utf16_to_utf8", Status);
        bs->FreePool(fn);
        return Status;
    }

    le = ino->children.Flink;

    while (le != &ino->children) {
        DIR_ITEM* di = &(_CR(le, inode_child, list_entry)->dir_item);

        if (di->n == fnlen && !memcmp(fn, di->name, fnlen)) {
            if (di->key.obj_type == TYPE_ROOT_ITEM) {
                LIST_ENTRY* le = vol->roots.Flink;

                *out_r = NULL;
                *out_inode = SUBVOL_ROOT_INODE;

                while (le != &vol->roots) {
                    root* r = _CR(le, root, list_entry);

                    if (r->id == di->key.obj_id)
                        *out_r = r;
                    else if (r->id > di->key.obj_id)
                        break;

                    le = le->Flink;
                }

                if (!*out_r) {
                    char s[100], *p;

                    p = stpcpy(s, "Could not find subvol ");
                    p = hex_to_str(p, di->key.obj_id);
                    p = stpcpy(p, ".\n");

                    do_print(s);

                    bs->FreePool(fn);

                    return EFI_NOT_FOUND;
                }
            } else {
                *out_r = ino->r;
                *out_inode = di->key.obj_id;
            }

            bs->FreePool(fn);

            return EFI_SUCCESS;
        }

        le = le->Flink;
    }

    for (le = ino->children.Flink; le != &ino->children; le = le->Flink) {
        DIR_ITEM* di = &(_CR(le, inode_child, list_entry)->dir_item);

        if (di->n == fnlen && name_eq_nocase(fn, di->name, fnlen)) {
            Status = dir_item_target(vol, ino->r, di, out_r, out_inode);
            bs->FreePool(fn);
            return Status;
        }
    }

    bs->FreePool(fn);

    return EFI_NOT_FOUND;
}

static void normalize_path(WCHAR* path) {
    size_t len = wcslen(path);

    for (unsigned int i = 1; i < len; i++) {
        if (path[i] == '\\' && path[i-1] == '\\') {
            // remove empty directory name
            memcpy(&path[i], &path[i+1], (len - i) * sizeof(WCHAR));
            len--;
            i--;
            continue;
        } else if (path[i] == '.' && path[i-1] == '\\' && (path[i+1] == 0 || path[i+1] == '\\')) {
            // remove .
            if (path[i+1] == '\\') {
                memcpy(&path[i], &path[i+2], (len - i - 1) * sizeof(WCHAR));
                len -= 2;
                i--;
                continue;
            } else if (path[i+1] == 0) {
                path[i] = 0;
                return;
            }
        } else if (i >= 3 && path[i] == '.' && path[i-1] == '.' && path[i-2] == '\\' && (path[i+1] == 0 || path[i+1] == '\\')) {
            unsigned int bs = 0;

            // remove ..

            for (int j = i - 3; j >= 0; j--) {
                if (path[j] == '\\') {
                    bs = j;
                    break;
                }
            }

            if (path[i+1] == '\\') {
                memcpy(&path[bs + 1], &path[i + 2], (len - i - 1) * sizeof(WCHAR));
                len -= i - bs + 1;
                i = bs;
                continue;
            } else {
                path[bs] = 0;
                return;
            }
        }
    }
}

static EFI_STATUS find_children(inode* ino) {
    EFI_STATUS Status;
    KEY searchkey;
    traverse_ptr tp;

    searchkey.obj_id = ino->inode;
    searchkey.obj_type = TYPE_DIR_INDEX;
    searchkey.offset = ino->position;

    Status = find_item(ino->vol, ino->r, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    while (tp.key->obj_id < ino->inode || (tp.key->obj_id == ino->inode && tp.key->obj_type < TYPE_DIR_INDEX)) {
        Status = next_item(ino->vol, &tp);

        if (Status == EFI_NOT_FOUND) { // no children
            ino->children_found = true;
            ino->dir_position = &ino->children;
            free_traverse_ptr(&tp);
            return EFI_SUCCESS;
        } else if (EFI_ERROR(Status)) {
            do_print_error("next_item", Status);
            free_traverse_ptr(&tp);
            return Status;
        }
    }

    while (tp.key->obj_id == ino->inode && tp.key->obj_type == TYPE_DIR_INDEX) {
        DIR_ITEM* di = (DIR_ITEM*)tp.item;

        if (tp.itemlen < sizeof(DIR_ITEM)) {
            char s[100], *p;

            p = stpcpy(s, "DIR_ITEM length was ");
            p = dec_to_str(p, tp.itemlen);
            p = stpcpy(p, " bytes, expected at least ");
            p = dec_to_str(p, sizeof(DIR_ITEM));
            p = stpcpy(p, ".\n");

            do_print(s);
        } else if (tp.itemlen < offsetof(DIR_ITEM, name[0]) + di->m + di->n) {
            char s[100], *p;

            p = stpcpy(s, "DIR_ITEM length was ");
            p = dec_to_str(p, tp.itemlen);
            p = stpcpy(p, " bytes, expected ");
            p = dec_to_str(p, offsetof(DIR_ITEM, name[0]) + di->m + di->n);
            p = stpcpy(p, ".\n");

            do_print(s);
        } else {
            inode_child* ic;

            Status = bs->AllocatePool(EfiBootServicesData, offsetof(inode_child, dir_item) + tp.itemlen, (void**)&ic);
            if (EFI_ERROR(Status)) {
                do_print_error("AllocatePool", Status);
                free_traverse_ptr(&tp);
                return Status;
            }

            memcpy(&ic->dir_item, tp.item, tp.itemlen);
            InsertTailList(&ino->children, &ic->list_entry);
        }

        Status = next_item(ino->vol, &tp);

        if (Status == EFI_NOT_FOUND)
            break;
        else if (EFI_ERROR(Status)) {
            do_print_error("next_item", Status);
            free_traverse_ptr(&tp);
            return Status;
        }
    }

    ino->children_found = true;
    ino->dir_position = ino->children.Flink;

    free_traverse_ptr(&tp);

    return EFI_SUCCESS;
}

static bool last_part_is(const WCHAR* path, const WCHAR* name) {
    size_t pathlen = wcslen(path), namelen = wcslen(name);

    if (pathlen < namelen || (pathlen > namelen && path[pathlen - namelen - 1] != '\\'))
        return false;

    for (size_t i = 0; i < namelen; i++) {
        WCHAR c1 = path[pathlen - namelen + i], c2 = name[i];

        if (c1 >= 'A' && c1 <= 'Z')
            c1 += 'a' - 'A';

        if (c2 >= 'A' && c2 <= 'Z')
            c2 += 'a' - 'A';

        if (c1 != c2)
            return false;
    }

    return true;
}

static EFI_STATUS EFIAPI file_open(struct _EFI_FILE_HANDLE* File, struct _EFI_FILE_HANDLE** NewHandle, CHAR16* FileName,
                                   UINT64 OpenMode, UINT64 Attributes) {
    EFI_STATUS Status;
    inode* ino = _CR(File, inode, proto);
    WCHAR* fn = FileName;
    root* r;
    uint64_t inode_num;
    inode* ino2;
    WCHAR* path;
    size_t pathlen;
    size_t ino_name_len = ino->name ? wcslen(ino->name) : 0;

    UNUSED(Attributes);

    if (ino->vol->watch_callback && last_part_is(FileName, ino->vol->watch_name))
        ino->vol->watch_callback();

    if (OpenMode & EFI_FILE_MODE_CREATE)
        return EFI_UNSUPPORTED;

    if (fn[0] == '\\') {
        pathlen = wcslen(fn);

        Status = bs->AllocatePool(EfiBootServicesData, (pathlen + 1) * sizeof(WCHAR), (void**)&path);
        if (EFI_ERROR(Status)) {
            do_print_error("AllocatePool", Status);
            return Status;
        }

        memcpy(path, fn, pathlen * sizeof(WCHAR));
        path[pathlen] = 0;
    } else {
        WCHAR* p;

        pathlen = wcslen(fn) + 1 + ino_name_len;

        Status = bs->AllocatePool(EfiBootServicesData, (pathlen + 1) * sizeof(WCHAR), (void**)&path);
        if (EFI_ERROR(Status)) {
            do_print_error("AllocatePool", Status);
            return Status;
        }

        if (ino->name) {
            memcpy(path, ino->name, ino_name_len * sizeof(WCHAR));
            p = &path[ino_name_len];

            *p = '\\';
            p++;
        } else {
            path[0] = '\\';
            p = &path[1];
        }

        memcpy(p, fn, wcslen(fn) * sizeof(WCHAR));
        p += wcslen(fn);

        *p = 0;
    }

    normalize_path(path);

    if (path[0] != 0 && path[1] != 0 && path[wcslen(path) - 1] == '\\')
        path[wcslen(path) - 1] = 0;

    if (path[0] == 0) {
        path[0] = '\\';
        path[1] = 0;
    }

    pathlen = wcslen(path);

    if (ino->name && pathlen > ino_name_len && !memcmp(ino->name, path, ino_name_len * sizeof(WCHAR)) && path[ino_name_len] == '\\') {
        r = ino->r;
        inode_num = ino->inode;
        fn = &path[ino_name_len + 1];
    } else {
        r = ino->vol->shown_root ? ino->vol->shown_root : ino->vol->fsroot;
        inode_num = SUBVOL_ROOT_INODE;
        fn = &path[1];
    }

    // FIXME - follow symlinks?

    while (true) {
        unsigned int backslash;

        if (fn[0] == 0)
            break;

        {
            unsigned int i = 0;

            while (fn[i] != '\\' && fn[i] != 0) {
                i++;
            }

            backslash = i;
        }

        if (backslash == 0) {
            fn++;
            continue;
        } else if (backslash == 1 && fn[0] == '.') {
            if (fn[1] == 0)
                break;

            fn += 2;
            continue;
        } else if (backslash == 2 && fn[0] == '.' && fn[1] == '.') {
            // shouldn't happen - removed by normalize_path
            return EFI_INVALID_PARAMETER;
        } else {
            if (r == ino->r && inode_num == ino->inode) {
                if (!ino->children_found) {
                    Status = find_children(ino);
                    if (EFI_ERROR(Status)) {
                        do_print_error("find_children", Status);
                        bs->FreePool(path);
                        return Status;
                    }
                }

                Status = find_file_in_dir_cached(ino->vol, ino, fn, backslash, &r, &inode_num);
                if (Status == EFI_NOT_FOUND) {
                    bs->FreePool(path);
                    return Status;
                } else if (EFI_ERROR(Status)) {
                    do_print_error("find_file_in_dir_cached", Status);
                    bs->FreePool(path);
                    return Status;
                }
            } else {
                Status = find_file_in_dir(ino->vol, r, inode_num, fn, backslash, &r, &inode_num);
                if (Status == EFI_NOT_FOUND) {
                    bs->FreePool(path);
                    return Status;
                } else if (EFI_ERROR(Status)) {
                    do_print_error("find_file_in_dir", Status);
                    bs->FreePool(path);
                    return Status;
                }
            }

            fn += backslash;

            if (fn[0] == '\\')
                fn++;
        }
    }

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(inode), (void**)&ino2);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        bs->FreePool(path);
        return Status;
    }

    memset(ino2, 0, sizeof(inode));

    populate_file_handle(&ino2->proto);

    InitializeListHead(&ino2->children);

    ino2->r = r;
    ino2->inode = inode_num;
    ino2->vol = ino->vol;
    ino2->name = path;
    // Writes skip copy-on-write and checksums, so only Windows' hibernation file may get them.
    ino2->may_write = r == ino->vol->fsroot && wcslen(path) == 13 && last_part_is(path, L"hiberfil.sys");

    *NewHandle = &ino2->proto;

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_close(struct _EFI_FILE_HANDLE* File) {
    inode* ino = _CR(File, inode, proto);

    while (!IsListEmpty(&ino->children)) {
        inode_child* ic = _CR(ino->children.Flink, inode_child, list_entry);

        RemoveEntryList(&ic->list_entry);
        bs->FreePool(ic);
    }

    if (ino->name)
        bs->FreePool(ino->name);

    if (ino->inode_loaded) {
        while (!IsListEmpty(&ino->extents)) {
            extent* ext = _CR(ino->extents.Flink, extent, list_entry);

            RemoveEntryList(&ext->list_entry);
            bs->FreePool(ext);
        }
    }

    bs->FreePool(ino);

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_delete(struct _EFI_FILE_HANDLE* File) {
    UNUSED(File);

    return EFI_UNSUPPORTED;
}

static EFI_STATUS read_dir(inode* ino, UINTN* bufsize, void* buf) {
    EFI_STATUS Status;
    DIR_ITEM* di;
    unsigned int fnlen;
    EFI_FILE_INFO* info;

    if (!ino->children_found) {
        Status = find_children(ino);
        if (EFI_ERROR(Status)) {
            do_print_error("find_children", Status);
            return Status;
        }
    }

    // no more entries
    if (ino->dir_position == &ino->children) {
        *bufsize = 0;
        return EFI_SUCCESS;
    }

    di = &(_CR(ino->dir_position, inode_child, list_entry)->dir_item);

    Status = utf8_to_utf16(NULL, 0, &fnlen, di->name, di->n);
    if (EFI_ERROR(Status)) {
        do_print_error("utf8_to_utf16", Status);
        return Status;
    }

    if (*bufsize < offsetof(EFI_FILE_INFO, FileName[0]) + fnlen + sizeof(WCHAR)) {
        *bufsize = offsetof(EFI_FILE_INFO, FileName[0]) + fnlen + sizeof(WCHAR);
        return EFI_BUFFER_TOO_SMALL;
    }

    *bufsize = offsetof(EFI_FILE_INFO, FileName[0]) + fnlen + sizeof(WCHAR);
    info = (EFI_FILE_INFO*)buf;

    info->Size = *bufsize;
    //info->FileSize = ino->inode_item.st_size; // FIXME
    //info->PhysicalSize = ino->inode_item.st_blocks; // FIXME
//         info->CreateTime; // FIXME
//         info->LastAccessTime; // FIXME
//         info->ModificationTime; // FIXME
    info->Attribute = di->type == BTRFS_TYPE_DIRECTORY ? EFI_FILE_DIRECTORY : 0;

    Status = utf8_to_utf16(info->FileName, fnlen, &fnlen, di->name, di->n);
    if (EFI_ERROR(Status)) {
        do_print_error("utf8_to_utf16", Status);
        return Status;
    }

    info->FileName[fnlen / sizeof(WCHAR)] = 0;

    ino->position++;
    ino->dir_position = ino->dir_position->Flink;

    return EFI_SUCCESS;
}

static void* zlib_alloc(void* opaque, unsigned int items, unsigned int size) {
    EFI_STATUS Status;
    void* r;

    UNUSED(opaque);

    Status = bs->AllocatePool(EfiBootServicesData, items * size, &r);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return NULL;
    }

    return r;
}

static void zlib_free(void* opaque, void* ptr) {
    UNUSED(opaque);

    bs->FreePool(ptr);
}

static EFI_STATUS zlib_decompress(uint8_t* inbuf, uint32_t inlen, uint8_t* outbuf, uint32_t outlen) {
    z_stream c_stream;
    int ret;

    c_stream.zalloc = zlib_alloc;
    c_stream.zfree = zlib_free;
    c_stream.opaque = (voidpf)0;

    ret = inflateInit(&c_stream);

    if (ret != Z_OK) {
        char s[255], *p;

        p = stpcpy(s, "inflateInit returned ");
        p = dec_to_str(p, ret);
        p = stpcpy(p, "\n");

        do_print(s);

        return EFI_INVALID_PARAMETER;
    }

    c_stream.next_in = inbuf;
    c_stream.avail_in = inlen;

    c_stream.next_out = outbuf;
    c_stream.avail_out = outlen;

    do {
        ret = inflate(&c_stream, Z_NO_FLUSH);

        if (ret != Z_OK && ret != Z_STREAM_END) {
            char s[255], *p;

            p = stpcpy(s, "inflate returned ");
            p = dec_to_str(p, ret);
            p = stpcpy(p, "\n");

            do_print(s);

            inflateEnd(&c_stream);
            return EFI_INVALID_PARAMETER;
        }

        if (c_stream.avail_out == 0)
            break;
    } while (ret != Z_STREAM_END);

    ret = inflateEnd(&c_stream);

    if (ret != Z_OK) {
        char s[255], *p;

        p = stpcpy(s, "inflateEnd returned ");
        p = dec_to_str(p, ret);
        p = stpcpy(p, "\n");

        do_print(s);

        return EFI_INVALID_PARAMETER;
    }

    return EFI_SUCCESS;
}

static void* zstd_malloc(void* opaque, size_t size) {
    EFI_STATUS Status;
    void* r;

    UNUSED(opaque);

    Status = bs->AllocatePool(EfiBootServicesData, size, &r);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return NULL;
    }

    return r;
}

static void zstd_free(void* opaque, void* address) {
    UNUSED(opaque);

    bs->FreePool(address);
}

static EFI_STATUS zstd_decompress(uint8_t* inbuf, uint32_t inlen, uint8_t* outbuf, uint32_t outlen) {
    EFI_STATUS Status;
    ZSTD_DStream* stream;
    size_t init_res, read;
    ZSTD_inBuffer input;
    ZSTD_outBuffer output;

    stream = ZSTD_createDStream_advanced(zstd_mem);

    if (!stream) {
        do_print("ZSTD_createDStream failed.\n");
        return EFI_INVALID_PARAMETER;
    }

    init_res = ZSTD_initDStream(stream);

    if (ZSTD_isError(init_res)) {
        char s[255], *p;

        p = stpcpy(s, "ZSTD_initDStream failed: ");
        p = stpcpy(p, ZSTD_getErrorName(init_res));
        p = stpcpy(p, "\n");

        do_print(s);

        Status = EFI_INVALID_PARAMETER;
        goto end;
    }

    input.src = inbuf;
    input.size = inlen;
    input.pos = 0;

    output.dst = outbuf;
    output.size = outlen;
    output.pos = 0;

    do {
        read = ZSTD_decompressStream(stream, &output, &input);

        if (ZSTD_isError(read)) {
            char s[255], *p;

            p = stpcpy(s, "ZSTD_decompressStream failed: ");
            p = stpcpy(p, ZSTD_getErrorName(init_res));
            p = stpcpy(p, "\n");

            do_print(s);

            Status = EFI_INVALID_PARAMETER;
            goto end;
        }

        if (output.pos == output.size)
            break;
    } while (read != 0);

    Status = EFI_SUCCESS;

end:
    ZSTD_freeDStream(stream);

    return Status;
}

static EFI_STATUS decompress(uint8_t type, uint8_t* in, uint32_t inlen, uint8_t* out, uint32_t outlen) {
    if (type == BTRFS_COMPRESSION_ZLIB)
        return zlib_decompress(in, inlen, out, outlen);
    else if (type == BTRFS_COMPRESSION_LZO) {
        if (inlen < sizeof(uint32_t)) {
            do_print("extent data was truncated\n");
            return EFI_INVALID_PARAMETER;
        }

        return lzo_decompress(in + sizeof(uint32_t), inlen - sizeof(uint32_t), out, outlen, sizeof(uint32_t));
    } else if (type == BTRFS_COMPRESSION_ZSTD)
        return zstd_decompress(in, inlen, out, outlen);

    return EFI_UNSUPPORTED;
}

static uint64_t extent_length(extent* ext) {
    if (ext->extent_data.type == EXTENT_TYPE_INLINE)
        return ext->extent_data.decoded_size;

    return ((EXTENT_DATA2*)&ext->extent_data.data[0])->num_bytes;
}

static EFI_STATUS read_file(inode* ino, UINTN* bufsize, void* buf) {
    EFI_STATUS Status;
    uint64_t start, end;
    LIST_ENTRY* le;
    bool has_csums;

    if (!ino->inode_loaded) {
        Status = load_inode(ino);
        if (EFI_ERROR(Status)) {
            do_print_error("load_inode", Status);
            return Status;
        }
    }

    // FIXME - check is actually file (check st_mode)

    has_csums = !(ino->inode_item.flags & BTRFS_INODE_NODATASUM);

    start = ino->position;

    if (start >= ino->inode_item.st_size) { // past end of file
        *bufsize = 0;
        return EFI_SUCCESS;
    }

    if (*bufsize > ino->inode_item.st_size - start)
        *bufsize = ino->inode_item.st_size - start;

    end = start + *bufsize;

    // holes read as zeroes
    memset(buf, 0, *bufsize);

    le = ino->extents.Flink;
    while (le != &ino->extents) {
        extent* ext = _CR(le, extent, list_entry);
        EXTENT_DATA* ed = &ext->extent_data;
        uint64_t len = extent_length(ext), from, to;
        uint8_t* dest;

        le = le->Flink;

        if (ext->offset >= end)
            break;

        if (ext->offset + len <= start)
            continue;

        // the part of this extent that was asked for
        from = start > ext->offset ? start - ext->offset : 0;
        to = (end < ext->offset + len ? end : ext->offset + len) - ext->offset;
        dest = (uint8_t*)buf + ext->offset + from - start;

        if (ed->compression != BTRFS_COMPRESSION_NONE && ed->compression != BTRFS_COMPRESSION_ZLIB &&
            ed->compression != BTRFS_COMPRESSION_LZO && ed->compression != BTRFS_COMPRESSION_ZSTD) {
            char s[255], *p;

            p = stpcpy(s, "unsupported compression type ");
            p = dec_to_str(p, ed->compression);
            p = stpcpy(p, "\n");

            do_print(s);

            return EFI_UNSUPPORTED;
        }

        if (ed->encryption != 0) {
            do_print("encryption not supported\n");
            return EFI_UNSUPPORTED;
        }

        if (ed->encoding != 0) {
            do_print("other encodings not supported\n");
            return EFI_UNSUPPORTED;
        }

        if (ed->type == EXTENT_TYPE_REGULAR && ed->compression == BTRFS_COMPRESSION_NONE) {
            EXTENT_DATA2* ed2 = (EXTENT_DATA2*)&ed->data[0];

            Status = io_range(ino->vol, false, has_csums, ed2->address + ed2->offset + from, to - from, dest);
            if (EFI_ERROR(Status)) {
                do_print_error("io_range", Status);
                return Status;
            }
        } else if (ed->type == EXTENT_TYPE_INLINE && ed->compression == BTRFS_COMPRESSION_NONE) {
            uint64_t stored = ext->size - offsetof(EXTENT_DATA, data[0]);

            if (to > stored)
                to = stored;

            if (to > from)
                memcpy(dest, &ed->data[from], to - from);
        } else if (ed->type == EXTENT_TYPE_REGULAR || ed->type == EXTENT_TYPE_INLINE) {
            EXTENT_DATA2* ed2 = (EXTENT_DATA2*)&ed->data[0];
            uint8_t* comp = ed->data;
            uint8_t* tmp;
            uint32_t complen = ext->size - offsetof(EXTENT_DATA, data[0]);
            uint64_t skip = 0;

            if (ed->decoded_size == 0 || ed->decoded_size > MAX_COMPRESSED_EXTENT ||
                (ed->type == EXTENT_TYPE_REGULAR && (ed2->size == 0 || ed2->size > MAX_COMPRESSED_EXTENT))) {
                do_print("ed->decoded_size was invalid\n");
                return EFI_INVALID_PARAMETER;
            }

            Status = bs->AllocatePool(EfiBootServicesData, ed->decoded_size, (void**)&tmp);
            if (EFI_ERROR(Status)) {
                do_print_error("AllocatePool", Status);
                return Status;
            }

            if (ed->type == EXTENT_TYPE_REGULAR) {
                complen = ed2->size;
                skip = ed2->offset;

                Status = bs->AllocatePool(EfiBootServicesData, complen, (void**)&comp);
                if (EFI_ERROR(Status)) {
                    do_print_error("AllocatePool", Status);
                    bs->FreePool(tmp);
                    return Status;
                }

                Status = io_range(ino->vol, false, has_csums, ed2->address, complen, comp);
                if (EFI_ERROR(Status)) {
                    do_print_error("io_range", Status);
                    bs->FreePool(comp);
                    bs->FreePool(tmp);
                    return Status;
                }
            }

            Status = decompress(ed->compression, comp, complen, tmp, ed->decoded_size);

            if (ed->type == EXTENT_TYPE_REGULAR)
                bs->FreePool(comp);

            if (EFI_ERROR(Status)) {
                do_print_error("decompress", Status);
                bs->FreePool(tmp);
                return Status;
            }

            if (skip > ed->decoded_size || skip + to > ed->decoded_size)
                to = ed->decoded_size > skip ? ed->decoded_size - skip : 0;

            if (to > from)
                memcpy(dest, tmp + skip + from, to - from);

            bs->FreePool(tmp);
        }
    }

    ino->position = end;

    return EFI_SUCCESS;
}

// Only changes data in place, without checksums. The resume loader marks the hibernation file's header as used.
static EFI_STATUS write_file(inode* ino, UINTN* bufsize, void* buf) {
    EFI_STATUS Status;
    uint64_t start, end, pos;
    LIST_ENTRY* le;

    if (!ino->may_write)
        return EFI_WRITE_PROTECTED;

    if (!ino->inode_loaded) {
        Status = load_inode(ino);
        if (EFI_ERROR(Status)) {
            do_print_error("load_inode", Status);
            return Status;
        }
    }

    if (ino->inode_item.st_mode & __S_IFDIR ||
        (ino->inode_item.flags & (BTRFS_INODE_NODATACOW | BTRFS_INODE_NODATASUM)) != (BTRFS_INODE_NODATACOW | BTRFS_INODE_NODATASUM))
        return EFI_UNSUPPORTED;

    start = pos = ino->position;
    end = start + *bufsize;

    if (end > ino->inode_item.st_size)
        return EFI_UNSUPPORTED;

    // First make sure that all of it can be written, so that nothing is left half done.
    for (le = ino->extents.Flink; le != &ino->extents && pos < end; le = le->Flink) {
        extent* ext = _CR(le, extent, list_entry);

        if (ext->offset + extent_length(ext) <= pos)
            continue;

        if (ext->offset > pos || ext->extent_data.type != EXTENT_TYPE_REGULAR ||
            ext->extent_data.compression != BTRFS_COMPRESSION_NONE || ext->extent_data.encryption != 0 ||
            ext->extent_data.encoding != 0)
            return EFI_UNSUPPORTED;

        pos = ext->offset + extent_length(ext);
    }

    if (pos < end)
        return EFI_UNSUPPORTED;

    for (le = ino->extents.Flink; le != &ino->extents; le = le->Flink) {
        extent* ext = _CR(le, extent, list_entry);
        EXTENT_DATA2* ed2 = (EXTENT_DATA2*)&ext->extent_data.data[0];
        uint64_t len = extent_length(ext), from, to;

        if (ext->offset >= end)
            break;

        if (ext->offset + len <= start)
            continue;

        from = start > ext->offset ? start - ext->offset : 0;
        to = (end < ext->offset + len ? end : ext->offset + len) - ext->offset;

        Status = io_range(ino->vol, true, false, ed2->address + ed2->offset + from, to - from,
                          (uint8_t*)buf + ext->offset + from - start);
        if (EFI_ERROR(Status)) {
            do_print_error("io_range", Status);
            return Status;
        }
    }

    // A power cut must not lose the mark: the session would come back on a disk that moved on.
    Status = ino->vol->block->FlushBlocks(ino->vol->block);
    if (EFI_ERROR(Status)) {
        do_print_error("FlushBlocks", Status);
        return Status;
    }

    ino->position = end;

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_read(struct _EFI_FILE_HANDLE* File, UINTN* BufferSize, VOID* Buffer) {
    EFI_STATUS Status;
    inode* ino = _CR(File, inode, proto);

    if (!ino->inode_loaded) {
        Status = load_inode(ino);
        if (EFI_ERROR(Status)) {
            do_print_error("load_inode", Status);
            return Status;
        }
    }

    if (ino->inode_item.st_mode & __S_IFDIR)
        return read_dir(ino, BufferSize, Buffer);
    else
        return read_file(ino, BufferSize, Buffer);
}

static EFI_STATUS EFIAPI file_write(struct _EFI_FILE_HANDLE* File, UINTN* BufferSize, VOID* Buffer) {
    return write_file(_CR(File, inode, proto), BufferSize, Buffer);
}

static EFI_STATUS load_inode(inode* ino) {
    EFI_STATUS Status;
    KEY searchkey;
    traverse_ptr tp;

    searchkey.obj_id = ino->inode;
    searchkey.obj_type = TYPE_INODE_ITEM;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(ino->vol, ino->r, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    if (tp.key->obj_id != searchkey.obj_id || tp.key->obj_type != searchkey.obj_type) {
        char s[100], *p;

        p = stpcpy(s, "Error finding INODE_ITEM for subvol ");
        p = hex_to_str(p, ino->r->id);
        p = stpcpy(p, ", inode ");
        p = hex_to_str(p, ino->inode);
        p = stpcpy(p, ".\n");

        do_print(s);

        free_traverse_ptr(&tp);

        return EFI_VOLUME_CORRUPTED;
    }

    if (tp.itemlen < sizeof(INODE_ITEM)) {
        char s[100], *p;

        p = stpcpy(s, "INODE_ITEM length was ");
        p = dec_to_str(p, tp.itemlen);
        p = stpcpy(p, " bytes, expected ");
        p = dec_to_str(p, sizeof(INODE_ITEM));
        p = stpcpy(p, ".\n");

        do_print(s);

        free_traverse_ptr(&tp);

        return EFI_VOLUME_CORRUPTED;
    }

    memcpy(&ino->inode_item, tp.item, sizeof(INODE_ITEM));

    InitializeListHead(&ino->extents);

    if (!(ino->inode_item.st_mode & __S_IFDIR)) {
        while (tp.key->obj_id == ino->inode && tp.key->obj_type <= TYPE_EXTENT_DATA) {
            if (tp.key->obj_type == TYPE_EXTENT_DATA && tp.itemlen >= offsetof(EXTENT_DATA, data[0])) {
                EXTENT_DATA* ed = (EXTENT_DATA*)tp.item;
                extent* ext;
                bool skip = false;

                if (ed->type > EXTENT_TYPE_PREALLOC || (ed->type != EXTENT_TYPE_INLINE &&
                    tp.itemlen < offsetof(EXTENT_DATA, data[0]) + sizeof(EXTENT_DATA2))) {
                    do_print("EXTENT_DATA is not valid\n");
                    Status = EFI_VOLUME_CORRUPTED;
                    goto fail;
                }

                if (ed->type == EXTENT_TYPE_PREALLOC)
                    skip = true;
                else if (ed->type == EXTENT_TYPE_REGULAR) {
                    EXTENT_DATA2* ed2 = (EXTENT_DATA2*)ed->data;

                    skip = ed2->address == 0 && ed2->size == 0; // skip sparse
                }

                if (!skip) {
                    Status = bs->AllocatePool(EfiBootServicesData, offsetof(extent, extent_data) + tp.itemlen, (void**)&ext);
                    if (EFI_ERROR(Status)) {
                        do_print_error("AllocatePool", Status);
                        goto fail;
                    }

                    ext->offset = tp.key->offset;
                    ext->size = tp.itemlen;
                    memcpy(&ext->extent_data, tp.item, tp.itemlen);

                    InsertTailList(&ino->extents, &ext->list_entry);

                    if (ext->offset + extent_length(ext) < ext->offset) {
                        do_print("EXTENT_DATA is not valid\n");
                        Status = EFI_VOLUME_CORRUPTED;
                        goto fail;
                    }
                }
            }

            Status = next_item(ino->vol, &tp);
            if (Status == EFI_NOT_FOUND)
                break;
            else if (EFI_ERROR(Status)) {
                do_print_error("next_item", Status);
                goto fail;
            }
        }
    }

    free_traverse_ptr(&tp);
    ino->inode_loaded = true;

    return EFI_SUCCESS;

fail:
    // A file with only some of its extents would read as zeroes in the missing places.
    while (!IsListEmpty(&ino->extents)) {
        extent* ext = _CR(ino->extents.Flink, extent, list_entry);

        RemoveEntryList(&ext->list_entry);
        bs->FreePool(ext);
    }

    free_traverse_ptr(&tp);

    return Status;
}

static EFI_STATUS EFIAPI file_set_position(struct _EFI_FILE_HANDLE* File, UINT64 Position) {
    EFI_STATUS Status;
    inode* ino = _CR(File, inode, proto);

    if (!ino->inode_loaded) {
        Status = load_inode(ino);
        if (EFI_ERROR(Status)) {
            do_print_error("load_inode", Status);
            return Status;
        }
    }

    if (ino->inode_item.st_mode & __S_IFDIR) {
        if (Position != 0)
            return EFI_UNSUPPORTED;

        ino->position = 0;
        ino->dir_position = ino->children.Flink;
    } else {
        if (Position == 0xffffffffffffffff)
            ino->position = ino->inode_item.st_size;
        else
            ino->position = Position;
    }

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_get_position(struct _EFI_FILE_HANDLE* File, UINT64* Position) {
    *Position = _CR(File, inode, proto)->position;

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_get_info(struct _EFI_FILE_HANDLE* File, EFI_GUID* InformationType, UINTN* BufferSize, VOID* Buffer) {
    EFI_STATUS Status;
    inode* ino = _CR(File, inode, proto);
    EFI_GUID guid = EFI_FILE_INFO_ID;

    if (!memcmp(InformationType, &guid, sizeof(EFI_GUID))) {
        unsigned int size = offsetof(EFI_FILE_INFO, FileName[0]) + sizeof(CHAR16);
        EFI_FILE_INFO* info = (EFI_FILE_INFO*)Buffer;
        size_t bs = 0;

        if (ino->name) {
            for (int i = wcslen(ino->name); i >= 0; i--) {
                if (ino->name[i] == '\\') {
                    bs = i;
                    break;
                }
            }

            size += (wcslen(ino->name) - bs - 1) * sizeof(WCHAR);
        }

        if (*BufferSize < size) {
            *BufferSize = size;
            return EFI_BUFFER_TOO_SMALL;
        }

        if (!ino->inode_loaded) {
            Status = load_inode(ino);
            if (EFI_ERROR(Status)) {
                do_print_error("load_inode", Status);
                return Status;
            }
        }

        info->Size = size;
        info->FileSize = ino->inode_item.st_size;
        info->PhysicalSize = ino->inode_item.st_blocks;
//         info->CreateTime; // FIXME
//         info->LastAccessTime; // FIXME
//         info->ModificationTime; // FIXME
        info->Attribute = ino->inode_item.st_mode & __S_IFDIR ? EFI_FILE_DIRECTORY : 0;

        if (ino->name)
            memcpy(info->FileName, &ino->name[bs + 1], (wcslen(ino->name) - bs) * sizeof(WCHAR));
        else
            info->FileName[0] = 0;

        // FIXME - get other attributes from DOSATTRIB xattr?

        return EFI_SUCCESS;
    } else {
        do_print("Unrecognized file info GUID.\n");
        return EFI_UNSUPPORTED;
    }
}

static EFI_STATUS EFIAPI file_set_info(struct _EFI_FILE_HANDLE* File, EFI_GUID* InformationType, UINTN BufferSize, VOID* Buffer) {
    UNUSED(Buffer);
    return EFI_UNSUPPORTED;
}

static EFI_STATUS file_flush(struct _EFI_FILE_HANDLE* File) {
    inode* ino = _CR(File, inode, proto);

    if (!ino->may_write)
        return EFI_SUCCESS;

    return ino->vol->block->FlushBlocks(ino->vol->block);
}

__inline static void populate_file_handle(EFI_FILE_PROTOCOL* h) {
    h->Revision = EFI_FILE_PROTOCOL_REVISION;
    h->Open = file_open;
    h->Close = file_close;
    h->Delete = file_delete;
    h->Read = file_read;
    h->Write = file_write;
    h->GetPosition = file_get_position;
    h->SetPosition = file_set_position;
    h->GetInfo = file_get_info;
    h->SetInfo = file_set_info;
    h->Flush = file_flush;
}

static EFI_STATUS EFIAPI open_volume(EFI_SIMPLE_FILE_SYSTEM_PROTOCOL* This, EFI_FILE_PROTOCOL** Root) {
    EFI_STATUS Status;
    volume* vol = _CR(This, volume, proto);
    inode* ino;

    if (!vol->chunks_loaded) {
        Status = load_chunks(vol);
        if (EFI_ERROR(Status)) {
            do_print_error("load_chunks", Status);
            return Status;
        }
    }

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(inode), (void**)&ino);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    memset(ino, 0, sizeof(inode));

    InitializeListHead(&ino->children);

    populate_file_handle(&ino->proto);

    ino->r = vol->shown_root ? vol->shown_root : vol->fsroot;
    ino->inode = SUBVOL_ROOT_INODE;
    ino->vol = vol;

    *Root = &ino->proto;

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI get_arc_name(EFI_QUIBBLE_PROTOCOL* This, char* ArcName, UINTN* ArcNameLen) {
    volume* vol = _CR(This, volume, quibble_proto);
    char* s;

    static const char prefix[] = "btrfs(";
    static const unsigned int needed_len = sizeof(prefix) - 1 + 37;

    if (*ArcNameLen < needed_len) {
        *ArcNameLen = needed_len;
        return EFI_BUFFER_TOO_SMALL;
    }

    *ArcNameLen = needed_len;

    strcpy(ArcName, prefix);
    memcpy(ArcName, prefix, sizeof(prefix) - 1);
    s = &ArcName[sizeof(prefix) - 1];

    for (unsigned int i = 0; i < 16; i++) {
        if ((vol->sb->uuid.uuid[i] >> 4) < 0xa)
            *s = (vol->sb->uuid.uuid[i] >> 4) + '0';
        else
            *s = (vol->sb->uuid.uuid[i] >> 4) + 'a' - 0xa;

        s++;

        if ((vol->sb->uuid.uuid[i] & 0xf) < 0xa)
            *s = (vol->sb->uuid.uuid[i] & 0xf) + '0';
        else
            *s = (vol->sb->uuid.uuid[i] & 0xf) + 'a' - 0xa;

        s++;

        if (i == 3 || i == 5 || i == 7 || i == 9) {
            *s = '-';
            s++;
        }
    }

    *s = ')';

    return EFI_SUCCESS;
}

static EFI_STATUS get_subvol_path(volume* vol, uint64_t subvol, LIST_ENTRY* pathbits, uint64_t* parent_subvol_num) {
    EFI_STATUS Status;
    KEY searchkey;
    traverse_ptr tp;
    ROOT_REF* rr;
    path_segment* ps;
    uint64_t dir_inode;
    unsigned int depth = 0;

    searchkey.obj_id = subvol;
    searchkey.obj_type = TYPE_ROOT_BACKREF;
    searchkey.offset = 0xffffffffffffffff;

    Status = find_item(vol, vol->root_root, &tp, &searchkey);
    if (EFI_ERROR(Status)) {
        do_print_error("find_item", Status);
        return Status;
    }

    if (tp.key->obj_id != searchkey.obj_id || tp.key->obj_type != searchkey.obj_type) {
        char s[100], *p;

        p = stpcpy(s, "ROOT_BACKREF not found for subvol ");
        p = hex_to_str(p, subvol);
        p = stpcpy(p, ".\n");

        do_print(s);

        free_traverse_ptr(&tp);
        return EFI_INVALID_PARAMETER;
    }

    if (tp.itemlen < sizeof(ROOT_REF) || tp.itemlen < offsetof(ROOT_REF, name[0]) + ((ROOT_REF*)tp.item)->n) {
        do_print("ROOT_BACKREF was truncated.\n");
        free_traverse_ptr(&tp);
        return EFI_INVALID_PARAMETER;
    }

    rr = (ROOT_REF*)tp.item;

    Status = bs->AllocatePool(EfiBootServicesData, offsetof(path_segment, name[0]) + rr->n + 1, (void**)&ps);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        free_traverse_ptr(&tp);
        return Status;
    }

    memcpy(ps->name, rr->name, rr->n);
    ps->name[rr->n] = 0;
    InsertHeadList(pathbits, &ps->list_entry);

    *parent_subvol_num = tp.key->offset;
    dir_inode = rr->dir;

    free_traverse_ptr(&tp);

    if (dir_inode != SUBVOL_ROOT_INODE) {
        LIST_ENTRY* le;
        root* parent_subvol = NULL;
        INODE_REF* ir;

        le = vol->roots.Flink;
        while (le != &vol->roots) {
            root* r2 = _CR(le, root, list_entry);

            if (r2->id == *parent_subvol_num) {
                parent_subvol = r2;
                break;
            }

            le = le->Flink;
        }

        if (!parent_subvol) {
            char s[100], *p;

            p = stpcpy(s, "Could not find subvol ");
            p = hex_to_str(p, *parent_subvol_num);
            p = stpcpy(p, ".\n");

            do_print(s);

            return EFI_INVALID_PARAMETER;
        }

        do {
            if (++depth > MAX_FOLDER_DEPTH) {
                do_print("A folder is inside itself.\n");
                return EFI_VOLUME_CORRUPTED;
            }

            searchkey.obj_id = dir_inode;
            searchkey.obj_type = TYPE_INODE_REF; // no hardlinks for directories, so should never be INODE_EXTREF
            searchkey.offset = 0xffffffffffffffff;

            Status = find_item(vol, parent_subvol, &tp, &searchkey);
            if (EFI_ERROR(Status)) {
                do_print_error("find_item", Status);
                return Status;
            }

            if (tp.key->obj_id != searchkey.obj_id || tp.key->obj_type != searchkey.obj_type) {
                char s[100], *p;

                p = stpcpy(s, "INODE_REF not found for inode ");
                p = hex_to_str(p, searchkey.obj_id);
                p = stpcpy(p, " in subvol ");
                p = hex_to_str(p, *parent_subvol_num);
                p = stpcpy(p, ".\n");

                do_print(s);

                free_traverse_ptr(&tp);
                return EFI_INVALID_PARAMETER;
            }

            if (tp.itemlen < sizeof(INODE_REF) || tp.itemlen < offsetof(INODE_REF, name[0]) + ((INODE_REF*)tp.item)->n) {
                do_print("INODE_REF was truncated.\n");
                free_traverse_ptr(&tp);
                return EFI_INVALID_PARAMETER;
            }

            ir = (INODE_REF*)tp.item;

            Status = bs->AllocatePool(EfiBootServicesData, offsetof(path_segment, name[0]) + ir->n + 1, (void**)&ps);
            if (EFI_ERROR(Status)) {
                do_print_error("AllocatePool", Status);
                free_traverse_ptr(&tp);
                return Status;
            }

            memcpy(ps->name, ir->name, ir->n);
            ps->name[ir->n] = 0;
            InsertHeadList(pathbits, &ps->list_entry);

            dir_inode = tp.key->offset;

            free_traverse_ptr(&tp);
        } while (dir_inode != SUBVOL_ROOT_INODE);
    }

    return EFI_SUCCESS;
}

static folder_owner find_owner(volume* vol, root* r, uint64_t inode_num) {
    KEY searchkey = { .obj_id = inode_num, .obj_type = TYPE_XATTR_ITEM, .offset = NTACL_HASH };
    folder_owner owner = { .known = false };
    traverse_ptr tp;

    if (EFI_ERROR(find_item(vol, r, &tp, &searchkey)))
        return owner;

    bool found = keycmp(tp.key, &searchkey) == 0 && owner_from_xattrs(tp.item, tp.itemlen, &owner);

    free_traverse_ptr(&tp);

    if (found)
        return owner;

    // Windows saves no rights when the owner is linked to a user of Linux: then their number says who it is.
    searchkey.obj_type = TYPE_INODE_ITEM;
    searchkey.offset = 0xffffffffffffffff;

    if (EFI_ERROR(find_item(vol, r, &tp, &searchkey)))
        return owner;

    if (tp.key->obj_id == inode_num && tp.key->obj_type == TYPE_INODE_ITEM && tp.itemlen >= sizeof(INODE_ITEM)) {
        owner.uid = ((INODE_ITEM*)tp.item)->st_uid;
        owner.known = true;
    }

    free_traverse_ptr(&tp);

    return owner;
}

static system_owners find_owners(volume* vol, root* r) {
    static WCHAR name[] = L"Windows";
    system_owners owners = { 0 };
    root* windows;
    uint64_t inode_num;

    owners.top = find_owner(vol, r, SUBVOL_ROOT_INODE);

    if (!EFI_ERROR(find_file_in_dir(vol, r, SUBVOL_ROOT_INODE, name, sizeof(name) / sizeof(WCHAR) - 1, &windows, &inode_num)))
        owners.windows = find_owner(vol, windows, inode_num);

    return owners;
}

static EFI_STATUS EFIAPI list_subvols(EFI_LIST_SUBVOLS_PROTOCOL* This, UINTN* Count, EFI_SUBVOL_INFO* Subvols) {
    EFI_STATUS Status;
    volume* vol = _CR(This, volume, list_subvols_proto);
    UINTN found = 0;

    if (!vol->chunks_loaded) {
        Status = load_chunks(vol);
        if (EFI_ERROR(Status)) {
            do_print_error("load_chunks", Status);
            return Status;
        }
    }

    system_owners normal = { 0 };

    if (*Count > 0 && vol->fsroot)
        normal = find_owners(vol, vol->fsroot);

    for (LIST_ENTRY* le = vol->roots.Flink; le != &vol->roots; le = le->Flink) {
        root* r = _CR(le, root, list_entry);
        LIST_ENTRY pathbits;
        uint64_t parent;

        // the top of the disk counts too: that Windows is the old one when a snapshot became the normal one
        if (r->id != BTRFS_ROOT_FSTREE && (r->id < 0x100 || r->id >= 0xffffffffffffff00))
            continue;

        if (found < *Count) {
            EFI_SUBVOL_INFO* info = &Subvols[found];
            size_t len;

            InitializeListHead(&pathbits);

            // a deleted subvolume that is still being cleaned up has no name
            if (r->id != BTRFS_ROOT_FSTREE && EFI_ERROR(get_subvol_path(vol, r->id, &pathbits, &parent)))
                continue;

            info->id = r->id;
            info->created = r->root_item.otime.seconds;
            info->readonly = r->root_item.flags & 1;
            info->is_default = r == vol->fsroot;

            system_owners owners = find_owners(vol, r);

            // nobody can make the top of the disk, so it counts as root's
            if (r->id == BTRFS_ROOT_FSTREE)
                owners.top = (folder_owner){ .known = true };

            info->owner = who_made(&owners, &normal);
            info->name[0] = 0;

            while (!IsListEmpty(&pathbits)) {
                path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);

                // the last segment is the subvolume's own name
                len = strlen(ps->name);

                if (len > sizeof(info->name) - 1)
                    len = sizeof(info->name) - 1;

                memcpy(info->name, ps->name, len);
                info->name[len] = 0;

                RemoveEntryList(&ps->list_entry);
                bs->FreePool(ps);
            }
        }

        found++;
    }

    Status = found > *Count ? EFI_BUFFER_TOO_SMALL : EFI_SUCCESS;
    *Count = found;

    return Status;
}

static EFI_STATUS EFIAPI show_subvol(EFI_OPEN_SUBVOL_PROTOCOL* This, UINT64 Subvol) {
    volume* vol = _CR(This, volume, open_subvol_proto);

    vol->shown_root = NULL;

    if (Subvol == 0)
        return EFI_SUCCESS;

    if (!vol->chunks_loaded) {
        EFI_STATUS Status = load_chunks(vol);
        if (EFI_ERROR(Status)) {
            do_print_error("load_chunks", Status);
            return Status;
        }
    }

    for (LIST_ENTRY* le = vol->roots.Flink; le != &vol->roots; le = le->Flink) {
        root* r = _CR(le, root, list_entry);

        if (r->id == Subvol) {
            vol->shown_root = r;
            return EFI_SUCCESS;
        }
    }

    return EFI_NOT_FOUND;
}

static EFI_STATUS EFIAPI open_subvol(EFI_OPEN_SUBVOL_PROTOCOL* This, UINT64 Subvol, EFI_FILE_HANDLE* File) {
    EFI_STATUS Status;
    volume* vol = _CR(This, volume, open_subvol_proto);
    inode* ino;
    root* r = NULL;
    LIST_ENTRY* le;
    WCHAR* name = NULL;

    if (!vol->chunks_loaded) {
        Status = load_chunks(vol);
        if (EFI_ERROR(Status)) {
            do_print_error("load_chunks", Status);
            return Status;
        }
    }

    le = vol->roots.Flink;
    while (le != &vol->roots) {
        root* r2 = _CR(le, root, list_entry);

        if (r2->id == Subvol) {
            r = r2;
            break;
        }

        le = le->Flink;
    }

    if (!r)
        return EFI_NOT_FOUND;


    if (Subvol != BTRFS_ROOT_FSTREE) {
        LIST_ENTRY pathbits;
        uint64_t root_num = Subvol;
        uint64_t parent;
        unsigned int depth = 0;
        unsigned int len, left;
        WCHAR* s;

        InitializeListHead(&pathbits);

        do {
            Status = ++depth > MAX_FOLDER_DEPTH ? EFI_VOLUME_CORRUPTED : get_subvol_path(vol, root_num, &pathbits, &parent);
            if (EFI_ERROR(Status)) {
                do_print_error("get_subvol_path", Status);

                while (!IsListEmpty(&pathbits)) {
                    path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);
                    RemoveEntryList(&ps->list_entry);
                    bs->FreePool(ps);
                }

                return Status;
            }

            root_num = parent;
        } while (parent != BTRFS_ROOT_FSTREE);

        len = 0;

        le = pathbits.Flink;
        while (le != &pathbits) {
            path_segment* ps = _CR(le, path_segment, list_entry);
            unsigned int pslen;

            Status = utf8_to_utf16(NULL, 0, &pslen, ps->name, strlen(ps->name));
            if (EFI_ERROR(Status)) {
                do_print_error("utf8_to_utf16", Status);

                while (!IsListEmpty(&pathbits)) {
                    path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);
                    RemoveEntryList(&ps->list_entry);
                    bs->FreePool(ps);
                }

                return Status;
            }

            len += pslen + sizeof(WCHAR);

            le = le->Flink;
        }

        Status = bs->AllocatePool(EfiBootServicesData, len, (void**)&name);
        if (EFI_ERROR(Status)) {
            do_print_error("AllocatePool", Status);

            while (!IsListEmpty(&pathbits)) {
                path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);
                RemoveEntryList(&ps->list_entry);
                bs->FreePool(ps);
            }

            return Status;
        }

        len -= sizeof(WCHAR);

        // assemble pathbits into path

        s = name;
        left = len;

        while (!IsListEmpty(&pathbits)) {
            path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);
            unsigned int pslen;

            RemoveEntryList(&ps->list_entry);

            if (s != name) { // not first
                *s = '\\';
                s++;
                left -= sizeof(WCHAR);
            }

            Status = utf8_to_utf16(s, left, &pslen, ps->name, strlen(ps->name));
            if (EFI_ERROR(Status)) {
                do_print_error("utf8_to_utf16", Status);

                bs->FreePool(ps);
                bs->FreePool(name);

                while (!IsListEmpty(&pathbits)) {
                    path_segment* ps = _CR(pathbits.Flink, path_segment, list_entry);
                    RemoveEntryList(&ps->list_entry);
                    bs->FreePool(ps);
                }

                return Status;
            }

            s += pslen / sizeof(WCHAR);
            left -= pslen;

            bs->FreePool(ps);
        }

        name[len / sizeof(WCHAR)] = 0;
    }

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(inode), (void**)&ino);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);

        if (name)
            bs->FreePool(name);

        return Status;
    }

    memset(ino, 0, sizeof(inode));

    InitializeListHead(&ino->children);

    populate_file_handle(&ino->proto);

    ino->r = r;
    ino->inode = SUBVOL_ROOT_INODE;
    ino->vol = vol;
    ino->name = name;

    *File = &ino->proto;

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI watch_file(EFI_WATCH_FILE_PROTOCOL* This, const CHAR16* Name, EFI_WATCH_FILE_CALLBACK Callback) {
    volume* vol = _CR(This, volume, watch_file_proto);

    vol->watch_name = Name;
    vol->watch_callback = Callback;

    return EFI_SUCCESS;
}

static EFI_STATUS get_driver_name(EFI_QUIBBLE_PROTOCOL* This, CHAR16* DriverName, UINTN* DriverNameLen) {
    static const CHAR16 name[] = L"btrfs";

    UNUSED(This);

    if (*DriverNameLen < sizeof(name)) {
        *DriverNameLen = sizeof(name);
        return EFI_BUFFER_TOO_SMALL;
    }

    *DriverNameLen = sizeof(name);

    memcpy(DriverName, name, sizeof(name));

    return EFI_SUCCESS;
}

// Uses the newest good superblock, as the Windows driver does.
static EFI_STATUS read_superblock(EFI_BLOCK_IO_PROTOCOL* block, uint32_t len, superblock* sb) {
    EFI_STATUS Status;
    uint32_t block_size = block->Media->BlockSize;
    uint64_t disk_size = (block->Media->LastBlock + 1) * block_size;
    superblock* copy;
    bool found;

    Status = block->ReadBlocks(block, block->Media->MediaId, superblock_addrs[0] / block_size, len, sb);
    if (EFI_ERROR(Status))
        return Status;

    // Another filesystem may have been made here, and it leaves btrfs's other superblocks where they were.
    if (sb->magic != BTRFS_MAGIC)
        return EFI_UNSUPPORTED;

    found = superblock_ok(sb, superblock_addrs[0], block_size);

    Status = bs->AllocatePool(EfiBootServicesData, len, (void**)&copy);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        return Status;
    }

    for (unsigned int i = 1; superblock_addrs[i] != 0 && superblock_addrs[i] + len <= disk_size; i++) {
        Status = block->ReadBlocks(block, block->Media->MediaId, superblock_addrs[i] / block_size, len, copy);

        if (EFI_ERROR(Status) || !superblock_ok(copy, superblock_addrs[i], block_size) ||
            memcmp(&copy->uuid, &sb->uuid, sizeof(BTRFS_UUID)) || (found && copy->generation <= sb->generation))
            continue;

        memcpy(sb, copy, len);
        found = true;
    }

    bs->FreePool(copy);

    if (!found) {
        do_print("Every superblock of this disk is damaged.\n");
        return EFI_VOLUME_CORRUPTED;
    }

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI drv_start(EFI_DRIVER_BINDING_PROTOCOL* This, EFI_HANDLE ControllerHandle,
                                   EFI_DEVICE_PATH_PROTOCOL* RemainingDevicePath) {
    EFI_STATUS Status;
    EFI_GUID disk_guid = EFI_DISK_IO_PROTOCOL_GUID;
    EFI_GUID block_guid = EFI_BLOCK_IO_PROTOCOL_GUID;
    EFI_GUID fs_guid = EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID;
    EFI_GUID quibble_guid = EFI_QUIBBLE_PROTOCOL_GUID;
    EFI_GUID open_subvol_guid = EFI_OPEN_SUBVOL_GUID;
    EFI_GUID list_subvols_guid = EFI_LIST_SUBVOLS_GUID;
    EFI_BLOCK_IO_PROTOCOL* block;
    uint32_t sblen;
    superblock* sb;
    volume* vol;
    LIST_ENTRY* le;
    EFI_DISK_IO_PROTOCOL* disk_io;
    EFI_GUID watch_file_guid = EFI_WATCH_FILE_GUID;

    UNUSED(RemainingDevicePath);

    le = volumes.Flink;
    while (le != &volumes) {
        volume* vol = _CR(le, volume, list_entry);

        if (vol->controller == ControllerHandle) // already set up
            return EFI_SUCCESS;

        le = le->Flink;
    }

    Status = bs->OpenProtocol(ControllerHandle, &block_guid, (void**)&block, This->DriverBindingHandle,
                              ControllerHandle, EFI_OPEN_PROTOCOL_GET_PROTOCOL);
    if (EFI_ERROR(Status))
        return Status;

    if (block->Media->BlockSize == 0) {
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        return EFI_UNSUPPORTED;
    }

    Status = bs->OpenProtocol(ControllerHandle, &disk_guid, (void**)&disk_io, This->DriverBindingHandle,
                              ControllerHandle, EFI_OPEN_PROTOCOL_BY_DRIVER);
    if (EFI_ERROR(Status)) {
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        return Status;
    }

    // FIXME - FAT driver also claims DISK_IO 2 protocol - do we need to?

    sblen = sector_align(sizeof(superblock), block->Media->BlockSize);

    Status = bs->AllocatePool(EfiBootServicesData, sblen, (void**)&sb);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);
        return Status;
    }

    Status = read_superblock(block, sblen, sb);
    if (EFI_ERROR(Status)) {
        bs->FreePool(sb);
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);
        return Status;
    }

    Status = bs->AllocatePool(EfiBootServicesData, sizeof(volume), (void**)&vol);
    if (EFI_ERROR(Status)) {
        do_print_error("AllocatePool", Status);
        bs->FreePool(sb);
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);
        return Status;
    }

    memset(vol, 0, sizeof(volume));

    if ((sb->incompat_flags & ~COMPAT_FLAGS) != 0) {
        char s[100], *p;

        p = stpcpy(s, "Cannot mount as unsupported incompat_flags (");
        p = hex_to_str(p, sb->incompat_flags & ~COMPAT_FLAGS);
        p = stpcpy(p, ").\r\n");

        do_print(s);

        bs->FreePool(sb);
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);
        return EFI_UNSUPPORTED;
    }

    vol->proto.Revision = EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_REVISION;
    vol->proto.OpenVolume = open_volume;

    vol->quibble_proto.GetArcName = get_arc_name;
    vol->quibble_proto.GetWindowsDriverName = get_driver_name;

    vol->open_subvol_proto.OpenSubvol = open_subvol;
    vol->open_subvol_proto.ShowSubvol = show_subvol;
    vol->list_subvols_proto.ListSubvols = list_subvols;

    Status = bs->InstallMultipleProtocolInterfaces(&ControllerHandle, &fs_guid, &vol->proto,
                                                   &quibble_guid, &vol->quibble_proto,
                                                   &open_subvol_guid, &vol->open_subvol_proto,
                                                   &list_subvols_guid, &vol->list_subvols_proto, NULL);
    if (EFI_ERROR(Status)) {
        do_print_error("InstallMultipleProtocolInterfaces", Status);
        bs->FreePool(sb);
        bs->FreePool(vol);
        bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
        bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);
        return Status;
    }

    vol->watch_file_proto.WatchFile = watch_file;

    Status = bs->InstallProtocolInterface(&ControllerHandle, &watch_file_guid, EFI_NATIVE_INTERFACE, &vol->watch_file_proto);
    if (EFI_ERROR(Status))
        do_print_error("InstallProtocolInterface", Status);

    vol->sb = sb;
    vol->controller = ControllerHandle;
    vol->block = block;
    vol->disk_io = disk_io;

    InsertTailList(&volumes, &vol->list_entry);

    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI drv_stop(EFI_DRIVER_BINDING_PROTOCOL* This, EFI_HANDLE ControllerHandle,
                                  UINTN NumberOfChildren, EFI_HANDLE* ChildHandleBuffer) {
    EFI_GUID disk_guid = EFI_DISK_IO_PROTOCOL_GUID;
    EFI_GUID block_guid = EFI_BLOCK_IO_PROTOCOL_GUID;

    // FIXME - free anything that needs freeing

    bs->CloseProtocol(ControllerHandle, &block_guid, This->DriverBindingHandle, ControllerHandle);
    bs->CloseProtocol(ControllerHandle, &disk_guid, This->DriverBindingHandle, ControllerHandle);

    UNUSED(NumberOfChildren);
    UNUSED(ChildHandleBuffer);

    return EFI_SUCCESS;
}

static void get_info_protocol(EFI_HANDLE image_handle) {
    EFI_GUID guid = EFI_QUIBBLE_INFO_PROTOCOL_GUID;
    EFI_HANDLE* handles = NULL;
    UINTN count;
    EFI_STATUS Status;

    Status = bs->LocateHandleBuffer(ByProtocol, &guid, NULL, &count, &handles);
    if (EFI_ERROR(Status))
        return;

    if (count == 0) {
        bs->FreePool(handles);
        return;
    }

    for (unsigned int i = 0; i < count; i++) {
        Status = bs->OpenProtocol(handles[i], &guid, (void**)&info_proto, image_handle, NULL,
                                  EFI_OPEN_PROTOCOL_BY_HANDLE_PROTOCOL);
        if (EFI_ERROR(Status))
            continue;

        break;
    }

    bs->FreePool(handles);
}

EFI_STATUS EFIAPI efi_main(EFI_HANDLE ImageHandle, EFI_SYSTEM_TABLE* SystemTable) {
    EFI_STATUS Status;
    EFI_GUID guid = EFI_DRIVER_BINDING_PROTOCOL_GUID;

    systable = SystemTable;
    bs = SystemTable->BootServices;

    get_info_protocol(ImageHandle);

    InitializeListHead(&volumes);

    drvbind.Supported = drv_supported;
    drvbind.Start = drv_start;
    drvbind.Stop = drv_stop;
    drvbind.Version = 0x10;
    drvbind.ImageHandle = ImageHandle;
    drvbind.DriverBindingHandle = ImageHandle;

    Status = bs->InstallProtocolInterface(&drvbind.DriverBindingHandle, &guid,
                                          EFI_NATIVE_INTERFACE, &drvbind);
    if (EFI_ERROR(Status)) {
        do_print_error("InstallProtocolInterface", Status);
        return Status;
    }

    return EFI_SUCCESS;
}
