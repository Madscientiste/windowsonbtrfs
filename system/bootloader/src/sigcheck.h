// Checks the signature of a Windows program (Authenticode), inside the file or in a catalog file.
// No firmware calls in here, so tests/loader-signatures can run it on Linux.
#pragma once

#include <stddef.h>
#include <stdint.h>

enum class sig_result {
    ok,
    no_signature,
    bad_format,     // the file or its signature is not laid out as expected
    wrong_hash,     // the signature is for other content: the file was changed
    bad_signature,  // the signature itself does not verify
    untrusted,      // signed, but not by a certificate that leads to one of ours
};

struct sig_cert {
    const uint8_t* der;
    size_t size;
};

// The certificates that everything must lead to. One that can't be read is left out. Null when none is left.
struct sig_trust;
sig_trust* sig_trust_new(const sig_cert* roots, size_t count);
void sig_trust_free(sig_trust* trust);

// Where the catalogs come from. get gives catalog number index, or false after the last one. The data only has
// to stay valid until the next call.
struct sig_catalogs {
    bool (*get)(void* context, size_t index, const uint8_t** data, size_t* size);
    void* context;
};

// The loader's rule: a good signature inside the program, or else a good catalog that lists the program.
// used gets the number of that catalog, or -1.
sig_result sig_check(const sig_trust* trust, const uint8_t* pe, size_t size, const sig_catalogs* catalogs, int* used);

// The parts of that rule, for the tests. First the signature inside the program.
sig_result sig_check_embedded(const sig_trust* trust, const uint8_t* pe, size_t size);

// The SHA-256 that a catalog lists for this program. False when the file is not a program.
bool sig_pe_hash(const uint8_t* pe, size_t size, uint8_t hash[32]);

// A quick look for the hash, to skip most catalogs without checking their signature.
bool sig_catalog_mentions(const uint8_t* catalog, size_t size, const uint8_t hash[32]);

// Checks the catalog's own signature, then that it lists the hash.
sig_result sig_check_catalog(const sig_trust* trust, const uint8_t* catalog, size_t size, const uint8_t hash[32]);

const char* sig_reason(sig_result result);

// What the person at the screen can do about a refused program.
const char* sig_advice(sig_result result);

// With Secure Boot on, only start options known to be harmless reach Windows. Blanks every other word, and
// tells dropped about each one.
void sig_safe_options(char* options, void (*dropped)(void* context, const char* word, size_t len), void* context);

// SPDX-License-Identifier: LGPL-3.0-or-later
