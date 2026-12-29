// SPDX-License-Identifier: LGPL-3.0-or-later
#pragma once

#include <stdint.h>
#include <stdbool.h>
#include "btrfs.h"

#define MAX_TREE_LEVEL 7

typedef struct {
    uint64_t address;
    uint64_t generation;
    uint8_t level;
    bool is_root; // only a root may be empty
} tree_block_info;

uint32_t calc_crc32c(uint32_t seed, const uint8_t* msg, unsigned int msglen);

bool superblock_ok(const superblock* sb, uint64_t disk_address, uint32_t block_size);
bool tree_block_ok(const superblock* sb, const tree_header* tree, const tree_block_info* expected);

// The checksum of one sector of file data.
uint32_t sector_csum(const superblock* sb, const uint8_t* sector);
