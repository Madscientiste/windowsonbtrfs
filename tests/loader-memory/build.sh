#!/usr/bin/env bash
# Builds the test program of the boot loader's start for Linux, with the sanitizers on.
# Usage: tests/loader-memory/build.sh OUT_DIR     (the program is OUT_DIR/test)
# It needs the sources that the first build of the boot loader downloads.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
. "$HERE/../../tools/lab/env.sh"
OUT="${1:?usage: build.sh OUT_DIR}"
SRC="$ROOT/system/bootloader/src"
CACHE="$LAB/cache"
FT="$CACHE/freetype-2.13.0" HB="$CACHE/harfbuzz-6.0.0"
[ -d "$HB" ] || die "no HarfBuzz in $CACHE: run system/bootloader/build.sh first"

sanitize=(-g -O1 -U_FORTIFY_SOURCE "-fsanitize=address,undefined" "-fno-sanitize=alignment,vptr,shift")
efi=(-isystem "$CACHE/gnu-efi-4.0.4/inc" -isystem "$CACHE/gnu-efi-4.0.4/inc/x86_64" "-I$OUT/src" "-I$ROOT/system/bootloader/libs")
fonts=("-I$FT/include" "-I$HB/src" -DFT_CONFIG_OPTION_DISABLE_STREAM_SUPPORT)
loader=(-std=c++20 -ffreestanding -fshort-wchar -fno-exceptions -w "-D__stdcall=__attribute__((ms_abi))" -include "$HERE/stubs/prelude.h" "-I$HERE/stubs")

# print.cpp and boot.cpp have stand-ins for parts of the C library. Here they would clash with the real ones.
cp -R "$SRC" "$OUT/src"
echo '#define LOADER_VERSION "test"' >"$OUT/src/config.h"
sed -i -E 's/\b_setjmp\b/loader_setjmp/; s/\b(getenv|strrchr|strncpy|strtoul|abort)\(/loader\1(/' "$OUT/src/menu/print.cpp"
sed -i '/^void print_string(/a test_log(s.data(), s.size());' "$OUT/src/menu/print.cpp"

# The fonts' libraries never change, and HarfBuzz alone takes half a minute.
LIBS="$CACHE/loader-memory-fonts-$(sha256sum <"$HERE/build.sh" | cut -c1-12)"
if [ ! -d "$LIBS" ]; then
    parts="$(mktemp -d -p "$CACHE" loader-memory-fonts.XXXX)"
    printf 'FT_USE_MODULE( %s )\n' 'FT_Module_Class, autofit_module_class' 'FT_Driver_ClassRec, tt_driver_class' \
        'FT_Module_Class, sfnt_module_class' 'FT_Renderer_Class, ft_smooth_renderer_class' >"$parts/ftmodule.h"
    # FreeType jumps with the loader's own code, not with that of Linux (main.cpp).
    cat >"$parts/setjmp.h" <<'END'
typedef long long jmp_buf[32];
int font_setjmp(jmp_buf) __attribute__((returns_twice));
void font_longjmp(jmp_buf, int) __attribute__((noreturn));
#define setjmp font_setjmp
#define longjmp font_longjmp
END
    jobs=()
    for f in base/ftbase base/ftinit base/ftbitmap base/ftglyph base/ftdebug gzip/ftgzip autofit/autofit truetype/truetype sfnt/sfnt smooth/smooth; do
        gcc "${sanitize[@]}" -w -DFT2_BUILD_LIBRARY '-DFT_CONFIG_MODULES_H=<ftmodule.h>' "-I$parts" "${fonts[@]}" \
            -c "$FT/src/$f.c" -o "$parts/ft-$(basename "$f").o" &
        jobs+=($!)
    done
    g++ "${sanitize[@]}" -w -std=c++17 -DHB_TINY -Dhb_malloc_impl=hb_malloc_impl2 -Dhb_calloc_impl=hb_calloc_impl2 \
        -Dhb_realloc_impl=hb_realloc_impl2 -Dhb_free_impl=hb_free_impl2 -c "$HB/src/harfbuzz.cc" -o "$parts/hb.o" &
    jobs+=($!)
    for job in "${jobs[@]}"; do wait "$job" || die "the font libraries do not build"; done
    mv -T "$parts" "$LIBS"
fi

jobs=()
for f in start/apiset start/bootlog start/debug start/funcoverride start/hw start/hivelog start/mem start/peload start/reg start/sleepnote start/spare menu/print misc; do
    g++ "${sanitize[@]}" "${loader[@]}" "${efi[@]}" "${fonts[@]}" -c "$OUT/src/$f.cpp" -o "$OUT/q-$(basename "$f").o" &
    jobs+=($!)
done
gcc "${sanitize[@]}" -c "$OUT/src/btrfs/crc32c.c" -o "$OUT/q-crc32c.o" &
jobs+=($!)
g++ "${sanitize[@]}" "${loader[@]}" "${efi[@]}" -c "$ROOT/system/bootloader/libs/tinymt32.cpp" -o "$OUT/q-tinymt32.o" &
jobs+=($!)
g++ "${sanitize[@]}" "${loader[@]}" "${efi[@]}" "${fonts[@]}" -c "$HERE/loader.cpp" -o "$OUT/q-boot.o" &
jobs+=($!)
g++ "${sanitize[@]}" -std=c++20 -Wall -fshort-wchar "-D__stdcall=__attribute__((ms_abi))" "${efi[@]}" -c "$HERE/main.cpp" -o "$OUT/main.o" &
jobs+=($!)
sed 's/"r"/"a"/' "$SRC/menu/font.s" | gcc -x assembler -c - "-Wa,-I$CACHE/selawik" -o "$OUT/font.o"
for job in "${jobs[@]}"; do wait "$job" || die "the test program does not build"; done

# The loader has its own text functions, for 16-bit letters. They get another name beside those of Linux.
names=()
for name in wcsncpy wcsncat wcslen wcsicmp strlen stricmp strnicmp strcmp strcpy stpcpy memcmp memcpy memset itow; do
    names+=(--redefine-sym "$name=loader_$name")
done
for f in "$OUT"/q-*.o; do objcopy "${names[@]}" "$f"; done
g++ "${sanitize[@]}" "$OUT"/*.o "$LIBS"/*.o -o "$OUT/test"
