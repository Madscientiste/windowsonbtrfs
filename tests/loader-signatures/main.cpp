// Runs the boot loader's signature check on Linux.
// main check ROOTS CATALOGS FILE...: says how each program is signed. Exits 1 when one is refused.
// main damage ROOTS CATALOGS FILE ROUNDS: changes one byte of the program at a time. Every copy must be refused.
// main fuzz ROOTS CATALOGS FILE ROUNDS: damages the signature of a program or a catalog. The sanitizers find
//     the mistakes.
// main unreadable ROOTS CATALOGS FILE: gives a program that only a catalog vouches for a signature nobody can
//     read. The catalog must still count.
// main options TEXT: prints the start options that the loader lets through when Secure Boot is on.
// ROOTS and CATALOGS are folders. ROOTS holds the trusted certificates as .der files.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <algorithm>
#include <chrono>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <random>
#include <string>
#include <vector>
#include "../../system/bootloader/src/signatures/sigcheck.h"

using bytes = std::vector<uint8_t>;
namespace fs = std::filesystem;

extern "C" void* sig_calloc(size_t count, size_t size) { return calloc(count, size); }
extern "C" void sig_free(void* p) { free(p); }
extern "C" int sig_no_snprintf(char*, size_t, const char*, ...) { return -1; }

static bytes load(const fs::path& name) {
    std::ifstream f(name, std::ios::binary);
    bytes data(std::istreambuf_iterator<char>(f), {});
    if (data.empty()) {
        fprintf(stderr, "can't read %s\n", name.c_str());
        exit(2);
    }
    return data;
}

static std::vector<fs::path> list(const char* dir, const char* extension) {
    std::vector<fs::path> files;
    for (auto& entry : fs::directory_iterator(dir)) {
        if (entry.path().extension() == extension)
            files.push_back(entry.path());
    }
    std::sort(files.begin(), files.end());
    return files;
}

static sig_trust* load_trust(const char* dir) {
    std::vector<bytes> ders;
    std::vector<sig_cert> roots;

    for (auto& file : list(dir, ".der"))
        ders.push_back(load(file));
    for (auto& der : ders)
        roots.push_back({der.data(), der.size()});
    sig_trust* trust = sig_trust_new(roots.data(), roots.size());
    if (!trust || roots.empty()) {
        fprintf(stderr, "no usable certificate in %s\n", dir);
        exit(2);
    }
    return trust;
}

static bool get_catalog(void* context, size_t index, const uint8_t** data, size_t* size) {
    auto& catalogs = *(std::vector<bytes>*)context;

    if (index >= catalogs.size())
        return false;
    *data = catalogs[index].data();
    *size = catalogs[index].size();
    return true;
}

static sig_result check(const sig_trust* trust, const bytes& pe, std::vector<bytes>& catalogs, int& catalog) {
    sig_catalogs source = {get_catalog, &catalogs};

    return sig_check(trust, pe.data(), pe.size(), &source, &catalog);
}

static std::vector<bytes> load_catalogs(const char* dir) {
    std::vector<bytes> catalogs;

    for (auto& name : list(dir, ".cat"))
        catalogs.push_back(load(name));
    return catalogs;
}

static int run_check(const sig_trust* trust, const char* catalog_dir, char** names, int count) {
    auto catalog_names = list(catalog_dir, ".cat");
    std::vector<bytes> catalogs = load_catalogs(catalog_dir);
    int inside = 0, by_catalog = 0, refused = 0, catalog;

    auto start = std::chrono::steady_clock::now();
    for (int i = 0; i < count; i++) {
        sig_result result = check(trust, load(names[i]), catalogs, catalog);

        if (result != sig_result::ok) {
            printf("refused: %s: %s\n", names[i], sig_reason(result));
            printf("advice: %s\n", sig_advice(result));
            refused++;
        } else if (catalog < 0)
            inside++;
        else {
            printf("catalog: %s: %s\n", names[i], catalog_names[catalog].filename().c_str());
            by_catalog++;
        }
    }
    auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - start).count();
    printf("%d signed inside, %d signed by a catalog, %d refused, %lld ms\n", inside, by_catalog, refused, (long long)ms);
    return refused ? 1 : 0;
}

static uint32_t le32(const bytes& pe, size_t at) {
    uint32_t v;
    memcpy(&v, pe.data() + at, 4);
    return v;
}

// Where the header of a program points to its signatures.
static size_t signature_pointer(const bytes& pe) {
    size_t optional = le32(pe, 0x3c) + 24;
    return optional + (pe[optional + 1] == 2 ? 112 : 96) + 4 * 8;
}

static int run_damage(const sig_trust* trust, const char* catalog_dir, const char* name, int rounds) {
    std::vector<bytes> all = load_catalogs(catalog_dir), none;
    bytes pe = load(name);
    std::mt19937 rnd(1);
    int catalog;

    if (check(trust, pe, all, catalog) != sig_result::ok) {
        printf("%s is refused before any damage\n", name);
        return 1;
    }
    // A search through every catalog is slow. A program signed inside only gets it for the first rounds.
    bool by_catalog = catalog >= 0;

    // The signature does not cover the checksum, the pointer to the signatures, or the signatures themselves.
    size_t checksum = le32(pe, 0x3c) + 24 + 64;
    size_t pointer = signature_pointer(pe);
    size_t signatures = le32(pe, pointer) ? le32(pe, pointer) : pe.size();

    for (int i = 0; i < rounds; i++) {
        bytes copy = pe;
        size_t at = rnd() % signatures;

        if ((at >= checksum && at < checksum + 4) || (at >= pointer && at < pointer + 8))
            continue;
        copy[at] ^= 1 << (rnd() % 8);
        if (check(trust, copy, by_catalog || i < 5 ? all : none, catalog) == sig_result::ok) {
            printf("%s: accepted with byte %zu changed\n", name, at);
            return 1;
        }
    }

    // A changed pointer makes the file a different one, so it has to be refused too.
    for (size_t at = pointer; at < pointer + 8; at++) {
        for (int bit = 0; bit < 8; bit++) {
            bytes copy = pe;
            copy[at] ^= 1 << bit;
            if (check(trust, copy, by_catalog ? all : none, catalog) == sig_result::ok) {
                printf("%s: accepted with the pointer to its signatures changed\n", name);
                return 1;
            }
        }
    }

    for (int i = 0; i < 10; i++) {
        bytes copy = pe;
        copy.resize(rnd() % pe.size());
        if (check(trust, copy, by_catalog ? all : none, catalog) == sig_result::ok) {
            printf("%s: accepted when cut to %zu bytes\n", name, copy.size());
            return 1;
        }
    }
    return 0;
}

static int run_fuzz(const sig_trust* trust, const char* name, int rounds) {
    bytes file = load(name);
    bool is_catalog = fs::path(name).extension() == ".cat";
    std::mt19937 rnd(1);
    uint8_t hash[32] = {};
    int accepted = 0;
    // Only the signatures are damaged here: the last part of a program, and all of a catalog.
    size_t from = is_catalog ? 0 : le32(file, signature_pointer(file));

    for (int i = 0; i < rounds; i++) {
        bytes copy = file;

        if (rnd() % 8 == 0)
            copy.resize(from + rnd() % (file.size() - from));
        for (int n = rnd() % 4 + 1; n > 0 && copy.size() > from; n--) {
            size_t at = from + rnd() % (copy.size() - from);
            // Mostly the first bytes: that is where the lengths are.
            if (rnd() % 2)
                at = from + rnd() % std::min<size_t>(copy.size() - from, 2048);
            copy[at] = rnd();
        }
        if (is_catalog)
            accepted += sig_check_catalog(trust, copy.data(), copy.size(), hash) == sig_result::ok;
        else
            accepted += sig_check_embedded(trust, copy.data(), copy.size()) == sig_result::ok;
    }
    // A program stays accepted when the damage is in the timestamp or in a spare certificate: nothing signs those,
    // and the program itself is unchanged. The same holds when a second signature inside the first is still whole.
    printf("%s: %d rounds, %d still accepted\n", name, rounds, accepted);
    return is_catalog && accepted ? 1 : 0;
}

static int run_unreadable(const sig_trust* trust, const char* catalog_dir, const char* name) {
    std::vector<bytes> catalogs = load_catalogs(catalog_dir);
    bytes pe = load(name);
    size_t pointer = signature_pointer(pe);
    int catalog;

    if (le32(pe, pointer) || check(trust, pe, catalogs, catalog) != sig_result::ok || catalog < 0) {
        printf("%s is not a program that only a catalog vouches for\n", name);
        return 1;
    }

    // Signing tools pad the program to 8 bytes, then add the signatures and point the header at them.
    pe.resize((pe.size() + 7) / 8 * 8);
    uint32_t entry[4] = {16, 0x00020200, 0xdeadbeef, 0xdeadbeef}; // length, type "signed data", then nonsense
    uint32_t where[2] = {(uint32_t)pe.size(), sizeof(entry)};
    memcpy(pe.data() + pointer, where, sizeof(where));
    pe.insert(pe.end(), (uint8_t*)entry, (uint8_t*)entry + sizeof(entry));

    sig_result result = check(trust, pe, catalogs, catalog);
    if (result != sig_result::ok) {
        printf("%s with an unreadable signature inside: %s\n", name, sig_reason(result));
        return 1;
    }
    return 0;
}

static void print_dropped(void*, const char* word, size_t len) {
    printf("dropped: %.*s\n", (int)len, word);
}

static int run_options(const char* text) {
    std::string options = text;

    sig_safe_options(options.data(), print_dropped, nullptr);
    printf("kept: [%s]\n", options.c_str());
    return 0;
}

int main(int argc, char** argv) {
    std::string mode = argc > 1 ? argv[1] : "";
    int result = 2;

    if (mode == "options" && argc == 3)
        return run_options(argv[2]);
    if (argc < 5 || (mode != "check" && mode != "unreadable" && argc != 6))
        return 2;
    sig_trust* trust = load_trust(argv[2]);
    if (mode == "check")
        result = run_check(trust, argv[3], argv + 4, argc - 4);
    else if (mode == "damage")
        result = run_damage(trust, argv[3], argv[4], atoi(argv[5]));
    else if (mode == "unreadable")
        result = run_unreadable(trust, argv[3], argv[4]);
    else if (mode == "fuzz")
        result = run_fuzz(trust, argv[4], atoi(argv[5]));
    sig_trust_free(trust);
    return result;
}
