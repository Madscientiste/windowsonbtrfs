// Windows looks for the DLLs of this program only in its own System32 folder, never beside the program.
typedef unsigned long long u64;
struct load_config {
    unsigned size, time, version, flags_clear, flags_set, timeout;
    u64 numbers[6];
    unsigned heap_flags;
    unsigned short pack, dll_flags;
    // Windows ignores all of this when the size is one of an old Windows.
    u64 more[30];
};
_Static_assert(__builtin_offsetof(struct load_config, dll_flags) == 78, "winnt.h: IMAGE_LOAD_CONFIG_DIRECTORY64");
const struct load_config _load_config_used = { .size = sizeof(struct load_config), .dll_flags = 0x800 };
#pragma comment(linker, "/include:_load_config_used")
