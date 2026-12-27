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

sig_result check_signer(const sig_trust* trust, span info, span certs, span content_type, span content) {
    const uint8_t* p = info.p;
    const uint8_t* end = info.end();
    span version, id, issuer_content, issuer, serial, alg, alg_oid, attrs, sig_alg, sig;
    span signed_type, signed_digest;
    mbedtls_md_type_t type;
    int tag;

    if (!take(p, end, MBEDTLS_ASN1_INTEGER, version) || !take(p, end, SEQUENCE, id) || !take(p, end, SEQUENCE, alg))
        return sig_result::bad_format;

    const uint8_t* q = id.p;
    if (!take_any(q, id.end(), tag, issuer_content, issuer) || !take(q, id.end(), MBEDTLS_ASN1_INTEGER, serial))
        return sig_result::bad_format;
    q = alg.p;
    if (!take(q, alg.end(), MBEDTLS_ASN1_OID, alg_oid))
        return sig_result::bad_format;
    if (!digest_type(alg_oid, type))
        return sig_result::untrusted;

    // What is signed is this list of attributes, not the content. One attribute holds the content's digest.
    const uint8_t* attrs_start = p;
    if (!take(p, end, CONTEXT_0, attrs) || !take(p, end, SEQUENCE, sig_alg) ||
        !take(p, end, MBEDTLS_ASN1_OCTET_STRING, sig))
        return sig_result::bad_format;

    for (q = attrs.p; q < attrs.end();) {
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
                 mbedtls_md_update(&ctx, attrs_start + 1, attrs.end() - attrs_start - 1) ||
                 mbedtls_md_finish(&ctx, digest);
    mbedtls_md_free(&ctx);
    if (failed)
        return sig_result::bad_format;

    mbedtls_x509_crt chain;
    sig_result result = sig_result::untrusted;
    uint32_t flags;

    mbedtls_x509_crt_init(&chain);
    if (build_chain(chain, certs, issuer, serial)) {
        if (mbedtls_pk_verify(&chain.pk, type, digest, digest_len, sig.p, sig.len))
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

// Checks a signed message (PKCS #7 SignedData) of the given type, and returns its content.
sig_result check_signed_data(const sig_trust* trust, span der, span content_type, span& content) {
    const uint8_t* p = der.p;
    span outer, name, wrapped, data, version, algs, inner, type, inner_wrapped, certs, crls, signers, signer;

    if (!take(p, der.end(), SEQUENCE, outer))
        return sig_result::bad_format;
    p = outer.p;
    if (!take(p, outer.end(), MBEDTLS_ASN1_OID, name) || !name.is(oid_signed_data) ||
        !take(p, outer.end(), CONTEXT_0, wrapped))
        return sig_result::bad_format;
    p = wrapped.p;
    if (!take(p, wrapped.end(), SEQUENCE, data))
        return sig_result::bad_format;

    p = data.p;
    if (!take(p, data.end(), MBEDTLS_ASN1_INTEGER, version) || !take(p, data.end(), SET, algs) ||
        !take(p, data.end(), SEQUENCE, inner))
        return sig_result::bad_format;
    if (p < data.end() && *p == CONTEXT_0 && !take(p, data.end(), CONTEXT_0, certs))
        return sig_result::bad_format;
    if (p < data.end() && *p == CONTEXT_1 && !take(p, data.end(), CONTEXT_1, crls))
        return sig_result::bad_format;
    if (!take(p, data.end(), SET, signers) || p != data.end())
        return sig_result::bad_format;

    p = inner.p;
    if (!take(p, inner.end(), MBEDTLS_ASN1_OID, type) || !type.is(content_type) ||
        !take(p, inner.end(), CONTEXT_0, inner_wrapped) || p != inner.end())
        return sig_result::bad_format;
    p = inner_wrapped.p;
    if (!take(p, inner_wrapped.end(), SEQUENCE, content) || p != inner_wrapped.end())
        return sig_result::bad_format;

    // Authenticode allows exactly one signer.
    p = signers.p;
    if (!take(p, signers.end(), SEQUENCE, signer) || p != signers.end())
        return sig_result::bad_format;
    return check_signer(trust, signer, certs, content_type, content);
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

sig_result check_program_signature(const sig_trust* trust, const uint8_t* pe, size_t size, const pe_layout& layout,
                                   span der) {
    span content, data;
    mbedtls_md_type_t type;
    uint8_t hash[MBEDTLS_MD_MAX_SIZE];

    sig_result result = check_signed_data(trust, der, oid_program_digest, content);
    if (result != sig_result::ok)
        return result;

    const uint8_t* p = content.p;
    span signed_hash;
    if (!take(p, content.end(), SEQUENCE, data) || !take_digest(p, content.end(), type, signed_hash))
        return sig_result::bad_format;
    if (!pe_hash(pe, size, layout, type, hash))
        return sig_result::bad_format;
    if (!signed_hash.is({hash, mbedtls_md_get_size(mbedtls_md_info_from_type(type))}))
        return sig_result::wrong_hash;
    return sig_result::ok;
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
    for (size_t i = 0; i < count; i++) {
        if (mbedtls_x509_crt_parse_der(&trust->roots, roots[i].der, roots[i].size)) {
            sig_trust_free(trust);
            return nullptr;
        }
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
            result = check_program_signature(trust, pe, size, layout, {pe + at + 8, length - 8});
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
    span list;

    sig_result result = check_signed_data(trust, {catalog, size}, oid_catalog_list, list);
    if (result != sig_result::ok)
        return result;
    return catalog_lists(list, hash) ? sig_result::ok : sig_result::wrong_hash;
}

sig_result sig_check(const sig_trust* trust, const uint8_t* pe, size_t size, const sig_catalogs* catalogs, int* used) {
    uint8_t hash[32];
    const uint8_t* catalog;
    size_t catalog_size;

    *used = -1;
    sig_result result = sig_check_embedded(trust, pe, size);
    if (result == sig_result::ok || result == sig_result::bad_format || !catalogs || !sig_pe_hash(pe, size, hash))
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
