/* The parts of Mbed TLS that the signature check needs: RSA, SHA-2, X.509. No files, no clock, no random numbers. */
#define MBEDTLS_ASN1_PARSE_C
#define MBEDTLS_ASN1_WRITE_C
#define MBEDTLS_BIGNUM_C
#define MBEDTLS_MD_C
#define MBEDTLS_OID_C
#define MBEDTLS_PK_C
#define MBEDTLS_PK_PARSE_C
#define MBEDTLS_PKCS1_V15
#define MBEDTLS_RSA_C
#define MBEDTLS_SHA224_C
#define MBEDTLS_SHA256_C
#define MBEDTLS_SHA384_C
#define MBEDTLS_SHA512_C
#define MBEDTLS_X509_USE_C
#define MBEDTLS_X509_CRT_PARSE_C
#define MBEDTLS_X509_REMOVE_INFO

/* A UEFI program has no C runtime. The loader and the Linux test each bring these two. */
#define MBEDTLS_PLATFORM_C
#define MBEDTLS_PLATFORM_MEMORY
#define MBEDTLS_PLATFORM_NO_STD_FUNCTIONS
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
void* sig_calloc(size_t count, size_t size);
void sig_free(void* p);
int sig_no_snprintf(char* s, size_t n, const char* format, ...);
#ifdef __cplusplus
}
#endif
#define MBEDTLS_PLATFORM_CALLOC_MACRO sig_calloc
#define MBEDTLS_PLATFORM_FREE_MACRO sig_free
#define MBEDTLS_PLATFORM_SNPRINTF_MACRO sig_no_snprintf
#define MBEDTLS_PLATFORM_EXIT_MACRO(x) for (;;) {}
#define MBEDTLS_PLATFORM_PRINTF_MACRO(...) 0
#define MBEDTLS_PLATFORM_FPRINTF_MACRO(...) 0
#define MBEDTLS_PLATFORM_VSNPRINTF_MACRO(...) 0
#define MBEDTLS_PLATFORM_SETBUF_MACRO(...) do {} while (0)

// SPDX-License-Identifier: LGPL-3.0-or-later
