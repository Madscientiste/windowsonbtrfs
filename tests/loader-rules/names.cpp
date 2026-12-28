// Builds the loader's longest messages about a driver, as Quibble's boot.cpp does, with the loader's own
// stpcpy_utf16. test.sh cuts that function out of the patched source. The sanitizer stops a write past the
// 255 bytes of a message.
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "stpcpy_utf16.inc"

static void messages(wchar_t letter) {
    wchar_t name[251];
    char s[255], *p;

    for (wchar_t& c : name)
        c = letter;
    name[250] = 0;

    p = stpcpy(s, "Loaded ");
    p = stpcpy_utf16(p, name);
    p = stpcpy(p, " at ");
    p = stpcpy(p, "fffff80012345000");
    p = stpcpy(p, ".\n");
    fputs(s, stdout);

    p = stpcpy(s, "Error when resolving imports for ");
    p = stpcpy_utf16(p, name);
    p = stpcpy(p, " and ");
    p = stpcpy_utf16(p, name);
    p = stpcpy(p, ".\n");
    fputs(s, stdout);
}

int main() {
    messages(L'a');
    messages(0x4e2d); // three bytes in a message
    return 0;
}
