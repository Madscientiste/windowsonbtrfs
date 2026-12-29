#include <string.h>
#include "hivelog.h"

// The rules are winload's, read from HvAnalyzeLogFiles and HvApplyLogFilesToHiveImage in Windows 11 24H2.

namespace {

constexpr uint32_t HEADER_SIZE = 0x1000;
constexpr uint32_t MAX_LENGTH = 0x7fffe000;
constexpr uint32_t FIRST_ENTRY = 0x200;

// Offsets in the header, which a log file repeats in its first 0x200 bytes.
constexpr size_t SEQUENCE1 = 0x4, SEQUENCE2 = 0x8, TIMESTAMP = 0xc, TYPE = 0x1c, LENGTH = 0x28, FLAGS = 0x90, CHECKSUM = 0x1fc,
                 BOOT_RECOVER = 0xffc;
constexpr uint32_t TYPE_PRIMARY = 0, TYPE_LOG = 6;

struct log_entry {
    uint32_t signature;
    uint32_t size;
    uint32_t flags;
    uint32_t seq;
    uint32_t length;
    uint32_t count;
    uint64_t data_hash;
    uint64_t header_hash;
};
static_assert(sizeof(log_entry) == 0x28);

struct page_ref {
    uint32_t offset;
    uint32_t size;
};

template<typename T>
T get(const uint8_t* p) {
    T v;

    memcpy(&v, p, sizeof(v));

    return v;
}

void put(uint8_t* p, uint32_t v) {
    memcpy(p, &v, sizeof(v));
}

uint32_t rotl(uint32_t x, unsigned n) {
    return (x << n) | (x >> (32 - n));
}

uint64_t marvin32(const uint8_t* data, size_t size) {
    uint32_t lo = 0x7a4e55c5, hi = 0x82ef4d88;

    auto mix = [&](uint32_t v) {
        lo += v;
        hi ^= lo;
        lo = rotl(lo, 20) + hi;
        hi = rotl(hi, 9) ^ lo;
        lo = rotl(lo, 27) + hi;
        hi = rotl(hi, 19);
    };

    while (size >= 4) {
        mix(get<uint32_t>(data));
        data += 4;
        size -= 4;
    }

    uint32_t last = 0x80;

    while (size > 0) {
        size--;
        last = (last << 8) | data[size];
    }

    mix(last);
    mix(0);

    return ((uint64_t)hi << 32) | lo;
}

bool valid_length(uint32_t length) {
    return length != 0 && length <= MAX_LENGTH && (length & 0xfff) == 0;
}

// The entry at this offset, if it is whole and has this sequence number.
bool read_entry(const hive_log& log, uint32_t offset, uint32_t seq, log_entry& entry) {
    if (log.size < sizeof(entry) || offset > log.size - sizeof(entry))
        return false;

    const uint8_t* p = log.data + offset;

    entry = get<log_entry>(p);

    if (memcmp(p, "HvLE", 4) != 0 || entry.size < sizeof(entry) || entry.size > log.size - offset)
        return false;

    if (entry.seq != seq || !valid_length(entry.length) || entry.count == 0)
        return false;

    uint64_t used = sizeof(entry) + (uint64_t)entry.count * sizeof(page_ref);

    if (used > entry.size)
        return false;

    if (marvin32(p, offsetof(log_entry, header_hash)) != entry.header_hash ||
        marvin32(p + sizeof(entry), entry.size - sizeof(entry)) != entry.data_hash)
        return false;

    for (uint32_t i = 0; i < entry.count; i++) {
        auto ref = get<page_ref>(p + sizeof(entry) + i * sizeof(page_ref));

        used += ref.size;

        if (used > entry.size || (uint64_t)ref.offset + ref.size > entry.length)
            return false;
    }

    return true;
}

struct log_range {
    bool valid = false;
    uint32_t first_seq, last_seq, length, end;
};

log_range read_log(const uint8_t* hive, bool header_ok, uint64_t timestamp, const hive_log& log) {
    log_range range;
    log_entry entry;

    if (log.size < FIRST_ENTRY || memcmp(log.data, "regf", 4) != 0)
        return range;

    uint32_t seq = get<uint32_t>(log.data + SEQUENCE1);

    if (seq != get<uint32_t>(log.data + SEQUENCE2) || get<uint64_t>(log.data + TIMESTAMP) != timestamp ||
        get<uint32_t>(log.data + TYPE) != TYPE_LOG || !valid_length(get<uint32_t>(log.data + LENGTH)) ||
        get<uint32_t>(log.data + CHECKSUM) != hive_checksum(log.data))
        return range;

    // Older than the hive: a leftover from before the last complete write.
    if (header_ok && (int32_t)(seq - get<uint32_t>(hive + SEQUENCE2)) < 0)
        return range;

    range.first_seq = seq;
    range.length = 0;
    range.end = FIRST_ENTRY;

    while (read_entry(log, range.end, seq, entry)) {
        range.valid = true;
        range.last_seq = seq++;
        range.end += entry.size;

        if (entry.length > range.length)
            range.length = entry.length;
    }

    return range;
}

} // namespace

uint32_t hive_checksum(const uint8_t* header) {
    uint32_t sum = 0;

    for (size_t i = 0; i < CHECKSUM; i += 4)
        sum ^= get<uint32_t>(header + i);

    return sum == 0xffffffff ? 0xfffffffe : sum == 0 ? 1 : sum;
}

bool hive_log_analyze(const uint8_t* hive, size_t size, bool header_ok, const hive_log logs[2], hive_log_plan& plan) {
    log_range ranges[2];
    uint64_t timestamp;

    if (header_ok)
        timestamp = get<uint64_t>(hive + TIMESTAMP);
    else if (size >= HEADER_SIZE + 0x20 && memcmp(hive + HEADER_SIZE, "hbin", 4) == 0)
        timestamp = get<uint64_t>(hive + HEADER_SIZE + 0x14);
    else
        return false;

    plan = {};

    for (unsigned i = 0; i < 2; i++) {
        ranges[i] = read_log(hive, header_ok, timestamp, logs[i]);

        if (ranges[i].valid)
            plan.order[plan.count++] = i;
    }

    if (plan.count == 0)
        return false;

    if (plan.count == 2) {
        if ((int32_t)(ranges[0].first_seq - ranges[1].first_seq) > 0) {
            plan.order[0] = 1;
            plan.order[1] = 0;
        }

        // Windows only moves to the other log once the hive is complete, so with a gap the newer log is enough.
        if (ranges[plan.order[0]].last_seq + 1 != ranges[plan.order[1]].first_seq) {
            plan.order[0] = plan.order[1];
            plan.count = 1;
        }
    }

    const auto& last = ranges[plan.order[plan.count - 1]];

    plan.first_seq = ranges[plan.order[0]].first_seq;
    plan.next_seq = last.last_seq + 1;
    plan.end = last.end;

    for (unsigned i = 0; i < plan.count; i++) {
        if (ranges[plan.order[i]].length > plan.length)
            plan.length = ranges[plan.order[i]].length;
    }

    return true;
}

void hive_log_apply(uint8_t* hive, const hive_log logs[2], const hive_log_plan& plan) {
    uint32_t length = 0;

    if (get<uint32_t>(hive + CHECKSUM) != hive_checksum(hive)) {
        memcpy(hive, logs[plan.order[0]].data, FIRST_ENTRY);
        memset(hive + FIRST_ENTRY, 0, HEADER_SIZE - FIRST_ENTRY);
        put(hive + TYPE, TYPE_PRIMARY);
    }

    for (unsigned i = 0; i < plan.count; i++) {
        const auto& log = logs[plan.order[i]];
        uint32_t offset = FIRST_ENTRY;
        uint32_t seq = get<uint32_t>(log.data + SEQUENCE1);
        log_entry entry;

        while (read_entry(log, offset, seq, entry)) {
            const uint8_t* refs = log.data + offset + sizeof(entry);
            const uint8_t* page = refs + entry.count * sizeof(page_ref);

            for (uint32_t j = 0; j < entry.count; j++) {
                auto ref = get<page_ref>(refs + j * sizeof(page_ref));

                memcpy(hive + HEADER_SIZE + ref.offset, page, ref.size);
                page += ref.size;
            }

            if (entry.flags & 1)
                put(hive + FLAGS, get<uint32_t>(hive + FLAGS) | 1);

            length = entry.length;
            offset += entry.size;
            seq++;
        }
    }

    put(hive + SEQUENCE1, plan.next_seq);
    put(hive + SEQUENCE2, plan.next_seq);
    put(hive + LENGTH, length);
    // Tells the kernel to write the whole hive back to the disk.
    put(hive + BOOT_RECOVER, 1);
    put(hive + CHECKSUM, hive_checksum(hive));
}

// SPDX-License-Identifier: LGPL-3.0-or-later
