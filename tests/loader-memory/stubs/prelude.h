// What mingw's string.h has and Linux' doesn't.
#pragma once
#include <stddef.h>
extern "C" {
int wcsicmp(const wchar_t* a, const wchar_t* b);
int stricmp(const char* a, const char* b);
int strnicmp(const char* a, const char* b, int n);
[[noreturn]] void loaderabort();
}
void test_log(const char* s, size_t size);
