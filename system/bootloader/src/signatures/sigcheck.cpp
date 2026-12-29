#include "sigcheck.h"
#include <string.h>
#include <mbedtls/asn1.h>
#include <mbedtls/md.h>
#include <mbedtls/oid.h>
#include <mbedtls/pk.h>
#include <mbedtls/platform.h>
#include <mbedtls/x509_crt.h>

struct sig_trust {
    mbedtls_x509_crt roots;
};

namespace {

struct span {
    const uint8_t* p = nullptr;
    size_t len = 0;

    const uint8_t* end() const { return p + len; }
    bool is(const span& other) const { return len == other.len && !memcmp(p, other.p, len); }
};

// constexpr on purpose: a UEFI program runs no start-up code, so a table filled at start would stay empty.
#define OID(name, ...) \
    constexpr uint8_t name##_bytes[] = {__VA_ARGS__}; \
    constexpr span name = {name##_bytes, sizeof(name##_bytes)}

OID(oid_signed_data, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02);
OID(oid_content_type, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03);
OID(oid_message_digest, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04);
OID(oid_program_digest, 0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x01, 0x04); // SPC_INDIRECT_DATA
OID(oid_catalog_list, 0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x0a, 0x01);         // szOID_CTL
OID(oid_nested_signature, 0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0x37, 0x02, 0x04, 0x01);

constexpr int SEQUENCE = MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SEQUENCE;
constexpr int SET = MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SET;
constexpr int CONTEXT_0 = MBEDTLS_ASN1_CONTEXT_SPECIFIC | MBEDTLS_ASN1_CONSTRUCTED;
constexpr int CONTEXT_1 = CONTEXT_0 | 1;

// No SHA-1: Windows 8 and later sign with SHA-2.
constexpr mbedtls_x509_crt_profile profile = {
    MBEDTLS_X509_ID_FLAG(MBEDTLS_MD_SHA256) | MBEDTLS_X509_ID_FLAG(MBEDTLS_MD_SHA384) |
        MBEDTLS_X509_ID_FLAG(MBEDTLS_MD_SHA512),
    MBEDTLS_X509_ID_FLAG(MBEDTLS_PK_RSA),
    0,
    2048,
};

// Takes the element of this type at p, and moves p past it.
bool take(const uint8_t*& p, const uint8_t* end, int tag, span& content) {
    unsigned char* q = (unsigned char*)p;
    size_t len;

    if (mbedtls_asn1_get_tag(&q, end, &len, tag))
        return false;
    content = {q, len};
    p = q + len;
    return true;
}

// The same for an element of any type. whole includes its header.
bool take_any(const uint8_t*& p, const uint8_t* end, int& tag, span& content, span& whole) {
    const uint8_t* start = p;

    if (p == end)
        return false;
    tag = *p;
    if (!take(p, end, tag, content))
        return false;
    whole = {start, (size_t)(p - start)};
    return true;
}

bool digest_type(span oid, mbedtls_md_type_t& type) {
    mbedtls_asn1_buf buf = {MBEDTLS_ASN1_OID, oid.len, (unsigned char*)oid.p};

    if (mbedtls_oid_get_md_alg(&buf, &type))
        return false;
    return type == MBEDTLS_MD_SHA256 || type == MBEDTLS_MD_SHA384 || type == MBEDTLS_MD_SHA512;
}

// Reads "algorithm, then digest", the form that both a program's signature and a catalog entry use.
bool take_digest(const uint8_t*& p, const uint8_t* end, mbedtls_md_type_t& type, span& digest) {
    span info, alg, alg_oid;

    if (!take(p, end, SEQUENCE, info))
        return false;
    const uint8_t* q = info.p;
    if (!take(q, info.end(), SEQUENCE, alg) || !take(q, info.end(), MBEDTLS_ASN1_OCTET_STRING, digest))
        return false;
    q = alg.p;
    return take(q, alg.end(), MBEDTLS_ASN1_OID, alg_oid) && digest_type(alg_oid, type);
}

// Finds the signer's certificate among those in the signature, puts it first and the others behind it.
bool build_chain(mbedtls_x509_crt& chain, span certs, span issuer, span serial) {
    span signer;

    for (const uint8_t* p = certs.p; p < certs.end() && !signer.p;) {
        mbedtls_x509_crt crt;
        span content, whole;
        int tag;

        if (!take_any(p, certs.end(), tag, content, whole))
            return false;
        mbedtls_x509_crt_init(&crt);
        if (!mbedtls_x509_crt_parse_der_nocopy(&crt, whole.p, whole.len) &&
            issuer.is({crt.issuer_raw.p, crt.issuer_raw.len}) && serial.is({crt.serial.p, crt.serial.len}))
            signer = whole;
        mbedtls_x509_crt_free(&crt);
    }

    if (!signer.p || mbedtls_x509_crt_parse_der_nocopy(&chain, signer.p, signer.len))
        return false;

    for (const uint8_t* p = certs.p; p < certs.end();) {
        span content, whole;
        int tag;

        if (!take_any(p, certs.end(), tag, content, whole))
            return false;
        // A certificate that can't be read may belong to the timestamp. The chain fails later if it was needed.
        if (whole.p != signer.p)
            mbedtls_x509_crt_parse_der_nocopy(&chain, whole.p, whole.len);
    }
    return true;
}

// One signer of a signed message (SignerInfo).
struct signer {
    span issuer, serial, digest_alg;
    span attrs_whole, attrs; // what the signer signed: a list of attributes, with and without its header
    span sig;
    span unsigned_attrs; // not signed, so anyone can change them
};

bool read_signer(span info, signer& s) {
    const uint8_t* p = info.p;
    const uint8_t* end = info.end();
    span version, id, issuer_content, alg, sig_alg;
    int tag;

    if (!take(p, end, MBEDTLS_ASN1_INTEGER, version) || !take(p, end, SEQUENCE, id) || !take(p, end, SEQUENCE, alg))
        return false;

    const uint8_t* q = id.p;
    if (!take_any(q, id.end(), tag, issuer_content, s.issuer) || !take(q, id.end(), MBEDTLS_ASN1_INTEGER, s.serial))
        return false;
    q = alg.p;
    if (!take(q, alg.end(), MBEDTLS_ASN1_OID, s.digest_alg))
        return false;

    const uint8_t* attrs_start = p;
    if (!take(p, end, CONTEXT_0, s.attrs) || !take(p, end, SEQUENCE, sig_alg) ||
        !take(p, end, MBEDTLS_ASN1_OCTET_STRING, s.sig))
        return false;
    s.attrs_whole = {attrs_start, (size_t)(s.attrs.end() - attrs_start)};
    if (p < end && !take(p, end, CONTEXT_1, s.unsigned_attrs))
        return false;
    return p == end;
}

sig_result check_signer(const sig_trust* trust, const signer& s, span certs, span content_type, span content) {
    span signed_type, signed_digest;
    mbedtls_md_type_t type;

    if (!digest_type(s.digest_alg, type))
        return sig_result::untrusted;

    // What is signed is the list of attributes, not the content. One attribute holds the content's digest.
    const span& attrs = s.attrs;
    for (const uint8_t* q = attrs.p; q < attrs.end();) {
        span attr, name, values;

        if (!take(q, attrs.end(), SEQUENCE, attr))
            return sig_result::bad_format;
        const uint8_t* a = attr.p;
        if (!take(a, attr.end(), MBEDTLS_ASN1_OID, name) || !take(a, attr.end(), SET, values))
            return sig_result::bad_format;
        a = values.p;
        if (name.is(oid_content_type) && !take(a, values.end(), MBEDTLS_ASN1_OID, signed_type))
            return sig_result::bad_format;
        if (name.is(oid_message_digest) && !take(a, values.end(), MBEDTLS_ASN1_OCTET_STRING, signed_digest))
            return sig_result::bad_format;
    }
    if (!signed_type.p || !signed_digest.p)
        return sig_result::bad_format;

    const mbedtls_md_info_t* md = mbedtls_md_info_from_type(type);
    uint8_t digest[MBEDTLS_MD_MAX_SIZE];
    size_t digest_len = mbedtls_md_get_size(md);

    if (mbedtls_md(md, content.p, content.len, digest))
        return sig_result::bad_format;
    if (!signed_type.is(content_type) || !signed_digest.is({digest, digest_len}))
        return sig_result::bad_signature;

    // The attributes are signed as a SET, but stored with another first byte.
    mbedtls_md_context_t ctx;
    const uint8_t set_tag = SET;
    mbedtls_md_init(&ctx);
    int failed = mbedtls_md_setup(&ctx, md, 0) || mbedtls_md_starts(&ctx) || mbedtls_md_update(&ctx, &set_tag, 1) ||
                 mbedtls_md_update(&ctx, s.attrs_whole.p + 1, s.attrs_whole.len - 1) ||
                 mbedtls_md_finish(&ctx, digest);
    mbedtls_md_free(&ctx);
    if (failed)
        return sig_result::bad_format;

    mbedtls_x509_crt chain;
    sig_result result = sig_result::untrusted;
    uint32_t flags;

    mbedtls_x509_crt_init(&chain);
    if (build_chain(chain, certs, s.issuer, s.serial)) {
        if (mbedtls_pk_verify(&chain.pk, type, digest, digest_len, s.sig.p, s.sig.len))
            result = sig_result::bad_signature;
        // A certificate without a list of uses counts as good for any use. Ask for the list.
        else if (!mbedtls_x509_crt_verify_with_profile(&chain, (mbedtls_x509_crt*)&trust->roots, nullptr, &profile,
                                                       nullptr, &flags, nullptr, nullptr) &&
                 mbedtls_x509_crt_has_ext_type(&chain, MBEDTLS_X509_EXT_EXTENDED_KEY_USAGE) &&
                 !mbedtls_x509_crt_check_extended_key_usage(&chain, MBEDTLS_OID_CODE_SIGNING,
                                                            MBEDTLS_OID_SIZE(MBEDTLS_OID_CODE_SIGNING)))
            result = sig_result::ok;
    }
    mbedtls_x509_crt_free(&chain);
    return result;
}

// A signed message (PKCS #7 SignedData) of the given type.
struct signed_data {
    span content, certs;
    signer by;
};

bool read_signed_data(span der, span content_type, signed_data& d) {
    const uint8_t* p = der.p;
    span outer, name, wrapped, data, version, algs, inner, type, inner_wrapped, crls, signers, info;

    if (!take(p, der.end(), SEQUENCE, outer))
        return false;
    p = outer.p;
    if (!take(p, outer.end(), MBEDTLS_ASN1_OID, name) || !name.is(oid_signed_data) ||
        !take(p, outer.end(), CONTEXT_0, wrapped))
        return false;
    p = wrapped.p;
    if (!take(p, wrapped.end(), SEQUENCE, data))
        return false;

    p = data.p;
    if (!take(p, data.end(), MBEDTLS_ASN1_INTEGER, version) || !take(p, data.end(), SET, algs) ||
        !take(p, data.end(), SEQUENCE, inner))
        return false;
    if (p < data.end() && *p == CONTEXT_0 && !take(p, data.end(), CONTEXT_0, d.certs))
        return false;
    if (p < data.end() && *p == CONTEXT_1 && !take(p, data.end(), CONTEXT_1, crls))
        return false;
    if (!take(p, data.end(), SET, signers) || p != data.end())
        return false;

    p = inner.p;
    if (!take(p, inner.end(), MBEDTLS_ASN1_OID, type) || !type.is(content_type) ||
        !take(p, inner.end(), CONTEXT_0, inner_wrapped) || p != inner.end())
        return false;
    p = inner_wrapped.p;
    if (!take(p, inner_wrapped.end(), SEQUENCE, d.content) || p != inner_wrapped.end())
        return false;

    // Authenticode allows exactly one signer.
    p = signers.p;
    return take(p, signers.end(), SEQUENCE, info) && p == signers.end() && read_signer(info, d.by);
}

uint32_t le16(const uint8_t* p) { return p[0] | p[1] << 8; }
uint32_t le32(const uint8_t* p) { return le16(p) | (uint32_t)le16(p + 2) << 16; }

// The three places that a program's signature does not cover: its checksum, the pointer to the signatures, and
// the signatures themselves, which must be the last thing in the file.
struct pe_layout {
    size_t checksum = 0;
    size_t pointer = 0;
    size_t signatures = 0; // zero without signatures
};

bool pe_parse(const uint8_t* pe, size_t size, pe_layout& layout) {
    if (size < 0x40 || pe[0] != 'M' || pe[1] != 'Z')
        return false;

    size_t header = le32(pe + 0x3c);
    if (header > size || size - header < 24 + 2 || memcmp(pe + header, "PE\0\0", 4))
        return false;

    size_t optional = header + 24;
    size_t optional_size = le16(pe + header + 20);
    uint32_t magic = le16(pe + optional);
    size_t count_at = magic == 0x20b ? 108 : 92;
    if (magic != 0x20b && magic != 0x10b)
        return false;
    if (size - optional < optional_size || optional_size < count_at + 4 + 5 * 8)
        return false;
    if (le32(pe + optional + count_at) < 5)
        return false;

    layout.checksum = optional + 64;
    layout.pointer = optional + count_at + 4 + 4 * 8;

    size_t start = le32(pe + layout.pointer);
    size_t length = le32(pe + layout.pointer + 4);
    if (!start && !length)
        return true;
    if (start < optional + optional_size || start > size || length != size - start || length < 8)
        return false;
    layout.signatures = start;
    return true;
}

bool pe_hash(const uint8_t* pe, size_t size, const pe_layout& layout, mbedtls_md_type_t type, uint8_t* hash) {
    static const uint8_t zeros[8] = {};
    size_t end = layout.signatures ? layout.signatures : size;
    mbedtls_md_context_t ctx;

    mbedtls_md_init(&ctx);
    int failed = mbedtls_md_setup(&ctx, mbedtls_md_info_from_type(type), 0) || mbedtls_md_starts(&ctx) ||
                 mbedtls_md_update(&ctx, pe, layout.checksum) ||
                 mbedtls_md_update(&ctx, pe + layout.checksum + 4, layout.pointer - layout.checksum - 4) ||
                 mbedtls_md_update(&ctx, pe + layout.pointer + 8, end - layout.pointer - 8) ||
                 // Signing tools pad a program to 8 bytes first, so a catalog lists the hash of the padded file.
                 (!layout.signatures && mbedtls_md_update(&ctx, zeros, (8 - size % 8) % 8)) ||
                 mbedtls_md_finish(&ctx, hash);
    mbedtls_md_free(&ctx);
    return !failed;
}

// Of two signatures, the one to report. "Changed after a signer we trust signed it" says more than the rest.
sig_result better(sig_result first, sig_result next) {
    if (first == sig_result::ok || next == sig_result::ok)
        return sig_result::ok;
    return first == sig_result::no_signature || next == sig_result::wrong_hash ? next : first;
}

sig_result check_program_signature(const sig_trust* trust, const uint8_t* pe, size_t size, const pe_layout& layout,
                                   span der, bool nested = false) {
    signed_data d;
    span data, signed_hash;
    mbedtls_md_type_t type;
    uint8_t hash[MBEDTLS_MD_MAX_SIZE];

    if (!read_signed_data(der, oid_program_digest, d))
        return sig_result::bad_format;

    sig_result result = check_signer(trust, d.by, d.certs, oid_program_digest, d.content);
    if (result == sig_result::ok) {
        const uint8_t* p = d.content.p;

        if (!take(p, d.content.end(), SEQUENCE, data) || !take_digest(p, d.content.end(), type, signed_hash) ||
            !pe_hash(pe, size, layout, type, hash))
            result = sig_result::bad_format;
        else if (!signed_hash.is({hash, mbedtls_md_get_size(mbedtls_md_info_from_type(type))}))
            result = sig_result::wrong_hash;
    }
    if (nested)
        return result;

    // A driver signed twice keeps its second signature inside the first one, as an unsigned attribute. The
    // first one is often SHA-1, for old Windows. The second one is a whole signature, checked like any other.
    for (const uint8_t* p = d.by.unsigned_attrs.p; p < d.by.unsigned_attrs.end() && result != sig_result::ok;) {
        span attr, name, values, value, whole;
        int tag;

        if (!take(p, d.by.unsigned_attrs.end(), SEQUENCE, attr))
            break;
        const uint8_t* a = attr.p;
        if (!take(a, attr.end(), MBEDTLS_ASN1_OID, name) || !take(a, attr.end(), SET, values) ||
            !name.is(oid_nested_signature))
            continue;
        for (a = values.p; result != sig_result::ok && take_any(a, values.end(), tag, value, whole);)
            result = better(result, check_program_signature(trust, pe, size, layout, whole, true));
    }
    return result;
}

// True when the signed list of a catalog holds this SHA-256 as the digest of a program.
bool catalog_lists(span list, const uint8_t hash[32]) {
    const uint8_t* p = list.p;
    span content, whole, subjects;
    bool after_date = false;
    int sequences = 0;
    int tag;

    // The list starts with a few optional fields. The files come in the second sequence after the date.
    while (!subjects.p) {
        if (!take_any(p, list.end(), tag, content, whole))
            return false;
        if (tag == MBEDTLS_ASN1_UTC_TIME || tag == MBEDTLS_ASN1_GENERALIZED_TIME)
            after_date = true;
        else if (after_date && tag == SEQUENCE && ++sequences == 2)
            subjects = content;
    }

    for (p = subjects.p; p < subjects.end();) {
        span subject, name, attrs;

        if (!take(p, subjects.end(), SEQUENCE, subject))
            return false;
        const uint8_t* q = subject.p;
        if (!take(q, subject.end(), MBEDTLS_ASN1_OCTET_STRING, name) || !take(q, subject.end(), SET, attrs))
            return false;

        for (q = attrs.p; q < attrs.end();) {
            span attr, attr_name, values, value, data, digest;
            mbedtls_md_type_t type;

            if (!take(q, attrs.end(), SEQUENCE, attr))
                return false;
            const uint8_t* a = attr.p;
            if (!take(a, attr.end(), MBEDTLS_ASN1_OID, attr_name) || !take(a, attr.end(), SET, values))
                return false;
            if (!attr_name.is(oid_program_digest))
                continue;
            a = values.p;
            if (!take(a, values.end(), SEQUENCE, value))
                return false;
            a = value.p;
            if (take(a, value.end(), SEQUENCE, data) && take_digest(a, value.end(), type, digest) &&
                type == MBEDTLS_MD_SHA256 && digest.is({hash, 32}))
                return true;
        }
    }
    return false;
}

}

sig_trust* sig_trust_new(const sig_cert* roots, size_t count) {
    auto trust = (sig_trust*)mbedtls_calloc(1, sizeof(sig_trust));

    if (!trust)
        return nullptr;
    mbedtls_x509_crt_init(&trust->roots);
    // One certificate that can't be read must not take the others with it.
    size_t usable = 0;
    for (size_t i = 0; i < count; i++)
        usable += !mbedtls_x509_crt_parse_der(&trust->roots, roots[i].der, roots[i].size);
    if (!usable) {
        sig_trust_free(trust);
        return nullptr;
    }
    return trust;
}

void sig_trust_free(sig_trust* trust) {
    mbedtls_x509_crt_free(&trust->roots);
    mbedtls_free(trust);
}

sig_result sig_check_embedded(const sig_trust* trust, const uint8_t* pe, size_t size) {
    pe_layout layout;

    if (!pe_parse(pe, size, layout))
        return sig_result::bad_format;
    if (!layout.signatures)
        return sig_result::no_signature;

    // A file can hold several signatures. One good one is enough.
    sig_result result = sig_result::no_signature;
    for (size_t at = layout.signatures; size - at >= 8;) {
        size_t length = le32(pe + at);
        uint32_t kind = le16(pe + at + 6);

        if (length < 8 || length > size - at)
            return sig_result::bad_format;
        if (kind == 2) { // WIN_CERT_TYPE_PKCS_SIGNED_DATA
            result = better(result, check_program_signature(trust, pe, size, layout, {pe + at + 8, length - 8}));
            if (result == sig_result::ok)
                return result;
        }
        at += length;
        at += (8 - at % 8) % 8;
        if (at > size)
            break;
    }
    return result;
}

bool sig_pe_hash(const uint8_t* pe, size_t size, uint8_t hash[32]) {
    pe_layout layout;

    return pe_parse(pe, size, layout) && pe_hash(pe, size, layout, MBEDTLS_MD_SHA256, hash);
}

bool sig_catalog_mentions(const uint8_t* catalog, size_t size, const uint8_t hash[32]) {
    for (size_t i = 0; i + 32 <= size; i++) {
        if (catalog[i] == hash[0] && !memcmp(catalog + i, hash, 32))
            return true;
    }
    return false;
}

sig_result sig_check_catalog(const sig_trust* trust, const uint8_t* catalog, size_t size, const uint8_t hash[32]) {
    signed_data d;

    if (!read_signed_data({catalog, size}, oid_catalog_list, d))
        return sig_result::bad_format;
    sig_result result = check_signer(trust, d.by, d.certs, oid_catalog_list, d.content);
    if (result != sig_result::ok)
        return result;
    return catalog_lists(d.content, hash) ? sig_result::ok : sig_result::wrong_hash;
}

sig_result sig_check(const sig_trust* trust, const uint8_t* pe, size_t size, const sig_catalogs* catalogs, int* used) {
    uint8_t hash[32];
    const uint8_t* catalog;
    size_t catalog_size;

    *used = -1;
    sig_result result = sig_check_embedded(trust, pe, size);
    // A catalog vouches for the program's content, so it still counts when the signature inside is unreadable.
    // Without readable headers there is no content to look up.
    if (result == sig_result::ok || !catalogs || !sig_pe_hash(pe, size, hash))
        return result;

    for (size_t i = 0; catalogs->get(catalogs->context, i, &catalog, &catalog_size); i++) {
        if (sig_catalog_mentions(catalog, catalog_size, hash) &&
            sig_check_catalog(trust, catalog, catalog_size, hash) == sig_result::ok) {
            *used = i;
            return sig_result::ok;
        }
    }
    return result;
}

const char* sig_reason(sig_result result) {
    switch (result) {
        case sig_result::ok: return "the signature is good";
        case sig_result::no_signature: return "it has no signature";
        case sig_result::bad_format: return "the file or its signature is damaged";
        case sig_result::wrong_hash: return "the file was changed after it was signed";
        case sig_result::bad_signature: return "its signature is wrong";
        case sig_result::untrusted: return "it is signed by a key that this loader does not trust";
    }
    return "";
}

const char* sig_advice(sig_result result) {
    switch (result) {
        case sig_result::no_signature:
        case sig_result::untrusted:
            return "This may be the original file: old drivers and unsigned drivers fail this check too.\n"
                   "Then this Windows only starts with Secure Boot off, or from a snapshot without the file.";
        default:
            return "Restart and pick a snapshot in the menu, or put the original file back.";
    }
}

namespace {

// The kernel looks for each of its seventy or so options anywhere in the text, so "X=TESTSIGNING" turns test
// mode on. Naming the bad ones can't keep up with that. A word passes only when all of it is one of these.
constexpr const char* safe_options[] = {"BASEVIDEO", "BOOTLOG", "CHECKSIGNATURES", "MSLOADER", "NOGUIBOOT", "NORESUME",
                                        "SAFEBOOT:MINIMAL", "SAFEBOOT:NETWORK", "SOS"};
constexpr char subvol[] = "SUBVOL="; // then the snapshot's number, in hexadecimal

char upper(char c) { return c >= 'a' && c <= 'z' ? c - 'a' + 'A' : c; }

bool starts(const char* word, size_t len, const char* name) {
    for (; *name; name++, word++, len--) {
        if (!len || upper(*word) != *name)
            return false;
    }
    return true;
}

bool hex(const char* s, size_t len) {
    for (size_t i = 0; i < len; i++) {
        char c = upper(s[i]);

        if (!(c >= '0' && c <= '9') && !(c >= 'A' && c <= 'F'))
            return false;
    }
    return len >= 1 && len <= 16;
}

bool safe_option(const char* word, size_t len) {
    for (const char* name : safe_options) {
        if (strlen(name) == len && starts(word, len, name))
            return true;
    }
    return starts(word, len, subvol) && hex(word + sizeof(subvol) - 1, len - (sizeof(subvol) - 1));
}

}

void sig_safe_options(char* options, void (*dropped)(void* context, const char* word, size_t len), void* context) {
    for (char* s = options; *s;) {
        // Tabs and the like end a word too. The loader itself only splits at spaces, so make them spaces.
        if ((unsigned char)*s <= ' ') {
            *s++ = ' ';
            continue;
        }

        char* end = s;
        while ((unsigned char)*end > ' ')
            end++;
        if (!safe_option(s, end - s)) {
            if (dropped)
                dropped(context, s, end - s);
            memset(s, ' ', end - s);
        }
        s = end;
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
