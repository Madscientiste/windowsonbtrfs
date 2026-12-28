/* Constants that Debian's mingw headers lack in kernel mode. Values from Microsoft's ntddk.h. */
#define FILE_DISPOSITION_DELETE 0x00000001
#define FILE_DISPOSITION_POSIX_SEMANTICS 0x00000002
#define FILE_DISPOSITION_FORCE_IMAGE_SECTION_CHECK 0x00000004
/* Clang knows this one, but its cpuid.h leaves it out once __try is on. */
void __cpuidex(int info[4], int leaf, int subleaf);
