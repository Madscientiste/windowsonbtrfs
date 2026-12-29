// Tells a good block of the disk from a damaged one.
// SPDX-License-Identifier: LGPL-3.0-or-later

#include <stddef.h>
#include <string.h>
#include "check.h"

#define CSUM_LEN sizeof(((tree_header*)0)->csum)

static bool block_csum_ok(const superblock* sb, const uint8_t* block, uint32_t size) {
    uint32_t csum;

    // Windows on btrfs always uses CRC32C. On another disk, a block passes without this check.
    if (sb->csum_type != CSUM_TYPE_CRC32C)
        return true;

    csum = ~calc_crc32c(0xffffffff, block + CSUM_LEN, size - CSUM_LEN);

    return !memcmp(&csum, block, sizeof(csum));
}

static bool is_power_of_2(uint32_t n) {
    return n != 0 && !(n & (n - 1));
}

bool superblock_ok(const superblock* sb, uint64_t disk_address, uint32_t block_size) {
    return sb->magic == BTRFS_MAGIC && sb->sb_phys_addr == disk_address &&
           block_csum_ok(sb, (const uint8_t*)sb, sizeof(superblock)) &&
           is_power_of_2(sb->sector_size) && sb->sector_size >= block_size && sb->sector_size <= 0x10000 &&
           is_power_of_2(sb->leaf_size) && sb->leaf_size >= sb->sector_size && sb->leaf_size >= 0x1000 &&
           sb->leaf_size <= 0x10000 && sb->n <= SYS_CHUNK_ARRAY_SIZE &&
           sb->root_level <= MAX_TREE_LEVEL && sb->chunk_root_level <= MAX_TREE_LEVEL;
}

bool tree_block_ok(const superblock* sb, const tree_header* tree, const tree_block_info* expected) {
    uint32_t room = sb->leaf_size - sizeof(tree_header);

    // A copy with an older generation is one that missed its last write.
    if (!block_csum_ok(sb, (const uint8_t*)tree, sb->leaf_size) || tree->address != expected->address ||
        tree->level != expected->level || tree->generation != expected->generation)
        return false;

    if (tree->num_items == 0)
        return tree->level == 0 && expected->is_root;

    if (tree->level != 0)
        return tree->num_items <= room / sizeof(internal_node);

    if (tree->num_items > room / sizeof(leaf_node))
        return false;

    for (uint32_t i = 0; i < tree->num_items; i++) {
        const leaf_node* node = (const leaf_node*)(tree + 1) + i;

        if (node->offset > room || node->size > room - node->offset)
            return false;
    }

    return true;
}

uint32_t sector_csum(const superblock* sb, const uint8_t* sector) {
    return ~calc_crc32c(0xffffffff, sector, sb->sector_size);
}
