// Runs Quibble's registry log replay on Linux.
// main replay SYSTEM LOG1 LOG2 OUT: repairs a hive and prints what was done.
// main fuzz SYSTEM LOG1 LOG2 ROUNDS: damages the inputs at random. The sanitizers find the mistakes.
#include <stdio.h>
#include <stdlib.h>
#include <fstream>
#include <iterator>
#include <random>
#include <string.h>
#include <string>
#include <vector>
#include "../../system/bootloader/src/start/hivelog.h"

using bytes = std::vector<uint8_t>;

static bytes load(const char* name) {
    std::ifstream f(name, std::ios::binary);
    return bytes(std::istreambuf_iterator<char>(f), {});
}

static bool replay(bytes& hive, const bytes& log1, const bytes& log2, hive_log_plan& plan) {
    hive_log logs[2] = {{log1.data(), log1.size()}, {log2.data(), log2.size()}};
    uint32_t sum;

    if (hive.size() < 0x1000)
        return false;
    memcpy(&sum, hive.data() + 0x1fc, 4);
    if (!hive_log_analyze(hive.data(), hive.size(), sum == hive_checksum(hive.data()), logs, plan))
        return false;
    if (hive.size() < 0x1000 + (size_t)plan.length)
        hive.resize(0x1000 + (size_t)plan.length);
    hive_log_apply(hive.data(), logs, plan);
    return true;
}

int main(int argc, char** argv) {
    if (argc != 6)
        return 2;
    bytes hive = load(argv[2]), log1 = load(argv[3]), log2 = load(argv[4]);
    hive_log_plan plan;

    if (std::string(argv[1]) == "replay") {
        if (!replay(hive, log1, log2, plan)) {
            puts("no log fits");
            return 1;
        }
        printf("logs %u, first is LOG%u, entries %u to %u, length %#x, end %#x\n", plan.count, plan.order[0] + 1,
               plan.first_seq, plan.next_seq - 1, plan.length, plan.end);
        std::ofstream(argv[5], std::ios::binary).write((char*)hive.data(), hive.size());
        return 0;
    }

    std::mt19937 rnd(1);
    int applied = 0;
    for (int i = 0; i < atoi(argv[5]); i++) {
        bytes h = hive, a = log1, b = log2;
        for (bytes* f : {&h, &a, &b}) {
            if (rnd() % 2 && !f->empty())
                f->resize(rnd() % f->size());
            // Damage near the start most of the time: that is where the headers are.
            for (unsigned n = rnd() % 4; n > 0 && !f->empty(); n--)
                (*f)[rnd() % (rnd() % 2 ? f->size() : std::min<size_t>(f->size(), 0x400))] = rnd();
        }
        applied += replay(h, a, b, plan);
    }
    printf("%d of %s damaged sets were still usable\n", applied, argv[5]);
}
