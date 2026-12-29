// Replays the registry's log files (Windows 8.1 and later) into a hive that Windows had no time to finish writing.
// No firmware calls in here, so tests/hive-log can run it on Linux.
#pragma once

#include <stddef.h>
#include <stdint.h>

struct hive_log {
    const uint8_t* data = nullptr;
    size_t size = 0;
};

struct hive_log_plan {
    unsigned count = 0;    // how many logs to apply
    unsigned order[2] = {};
    uint32_t length = 0;   // of the hive's bins afterwards, without the header page
    uint32_t first_seq = 0;
    uint32_t next_seq = 0;
    uint32_t end = 0;      // of the entries, in the last log applied
};

uint32_t hive_checksum(const uint8_t* header);

// header_ok: the hive's header has the right checksum. False means no log fits.
bool hive_log_analyze(const uint8_t* hive, size_t size, bool header_ok, const hive_log logs[2], hive_log_plan& plan);

// The hive's buffer must hold 0x1000 + plan.length bytes.
void hive_log_apply(uint8_t* hive, const hive_log logs[2], const hive_log_plan& plan);

// SPDX-License-Identifier: LGPL-3.0-or-later
