/* Symbols that Quibble's bundled font libraries want from the C runtime when built with
 * mingw-w64 13 or newer. A UEFI program has no C runtime, so linking the real one would
 * add a DLL import and the firmware would refuse the file. */
#include <stddef.h>

extern int _setjmp(void *buf, void *frame); /* Quibble's own stub, in print.cpp */
int (*__imp__setjmp)(void *, void *) = _setjmp;

/* Only reached for BDF fonts and HarfBuzz's text dumps, which Quibble never uses. */
int sprintf(char *out, const char *fmt, ...) {
    (void)fmt;
    out[0] = 0;
    return 0;
}

int __mingw_snprintf(char *out, size_t size, const char *fmt, ...) {
    (void)fmt;
    if (size)
        out[0] = 0;
    return 0;
}

// SPDX-License-Identifier: LGPL-3.0-or-later
