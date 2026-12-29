# The boot loader (quibble.efi) and its btrfs reader (btrfs.efi). build.sh passes the places of the libraries:
# FREETYPE_DIR, HARFBUZZ_DIR, MBEDTLS_DIR, GNU_EFI_DIR and FONT_DIR.
cmake_minimum_required(VERSION 3.22)
project(quibble VERSION 20230328 LANGUAGES C CXX ASM)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# The firmware has no stack guard page and no C runtime.
add_compile_options(-fno-stack-check -fno-stack-protector -mno-stack-arg-probe)
include_directories(SYSTEM ${GNU_EFI_DIR}/inc ${GNU_EFI_DIR}/inc/x86_64)

# FreeType draws the letters of the menu, and HarfBuzz places them.
set(CMAKE_POLICY_DEFAULT_CMP0077 NEW)
foreach(part BZIP2 HARFBUZZ PNG ZLIB BROTLI)
    set(FT_DISABLE_${part} TRUE)
endforeach()
add_compile_definitions(FT_CONFIG_OPTION_DISABLE_STREAM_SUPPORT)
add_subdirectory(${FREETYPE_DIR} freetype EXCLUDE_FROM_ALL)
add_subdirectory(${HARFBUZZ_DIR} harfbuzz EXCLUDE_FROM_ALL)
target_compile_definitions(harfbuzz PRIVATE HB_TINY hb_malloc_impl=hb_malloc_impl2 hb_calloc_impl=hb_calloc_impl2
    hb_realloc_impl=hb_realloc_impl2 hb_free_impl=hb_free_impl2)
target_compile_options(harfbuzz PRIVATE -Wa,-mbig-obj)

# Mbed TLS does the cryptography of the signature check: RSA, SHA-2 and X.509 only.
set(MBEDTLS_FILES asn1parse asn1write bignum bignum_core constant_time md oid pk pk_wrap pkparse platform_util
    rsa rsa_alt_helpers sha256 sha512 x509 x509_crt)
list(TRANSFORM MBEDTLS_FILES PREPEND ${MBEDTLS_DIR}/library/)
list(TRANSFORM MBEDTLS_FILES APPEND .c)
add_library(mbedcrypto STATIC ${MBEDTLS_FILES})
target_include_directories(mbedcrypto PUBLIC ${MBEDTLS_DIR}/include)
target_compile_definitions(mbedcrypto PUBLIC MBEDTLS_CONFIG_FILE="${CMAKE_SOURCE_DIR}/src/mbedtls-config.h")
target_compile_options(mbedcrypto PRIVATE -ffreestanding -fno-builtin)

configure_file(src/config.h.in config.h)

add_executable(quibble src/apiset.cpp
    src/boot.cpp
    src/debug.cpp
    src/funcoverride.cpp
    src/hw.cpp
    src/hivelog.cpp
    src/mem.cpp
    src/menu.cpp
    src/picker.cpp
    src/misc.cpp
    src/peload.cpp
    src/reg.cpp
    src/sigcheck.cpp
    ${CMAKE_BINARY_DIR}/sigkeys.cpp
    src/sigload.cpp
    src/tinymt32.cpp
    src/print.cpp
    src/font.s)
target_include_directories(quibble PRIVATE src ${CMAKE_BINARY_DIR})
target_compile_definitions(quibble PRIVATE __x86_64__)
target_compile_options(quibble PRIVATE -ffreestanding -fno-exceptions -Wall -Wextra -Wno-address-of-packed-member
    -Werror=pointer-arith -Wno-dangling-reference)
set_property(SOURCE src/font.s APPEND PROPERTY COMPILE_OPTIONS -Wa,-I${FONT_DIR})
target_link_options(quibble PRIVATE -nostartfiles -shared -Wl,--subsystem,10 -eefi_main)
target_link_libraries(quibble freetype harfbuzz mbedcrypto)

add_executable(btrfs btrfs/src/btrfs.c
    btrfs/src/crc32c.c
    btrfs/src/misc.c
    btrfs/src/zlib/adler32.c
    btrfs/src/zlib/deflate.c
    btrfs/src/zlib/inffast.c
    btrfs/src/zlib/inflate.c
    btrfs/src/zlib/inftrees.c
    btrfs/src/zlib/trees.c
    btrfs/src/zlib/zutil.c
    btrfs/src/lzo.c
    btrfs/src/xxhash.c
    btrfs/src/zstd/entropy_common.c
    btrfs/src/zstd/error_private.c
    btrfs/src/zstd/fse_decompress.c
    btrfs/src/zstd/huf_decompress.c
    btrfs/src/zstd/zstd_common.c
    btrfs/src/zstd/zstd_ddict.c
    btrfs/src/zstd/zstd_decompress.c
    btrfs/src/zstd/zstd_decompress_block.c)
target_compile_options(btrfs PRIVATE -ffreestanding -Werror-implicit-function-declaration)
target_link_options(btrfs PRIVATE -nostartfiles -shared -Wl,--subsystem,11 -eefi_main)

set_target_properties(quibble btrfs PROPERTIES SUFFIX .efi)
