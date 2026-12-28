// Which file system name a program gets when it asks: the true one, or "NTFS".
// The list of Windows files that need "NTFS" comes from system/driver/ntfs-checks.toml.

#include "btrfs_drv.h"
#include "name-policy.h"
#include "ntfs-checks.h"

#define MAX_FRAMES 256
#define MAX_PATH_BYTES 1024
#define MemoryMappedFilenameInformation 2

NTSYSAPI NTSTATUS NTAPI ZwQueryVirtualMemory(HANDLE process, PVOID address, int info_class, PVOID info, SIZE_T length,
                                             PSIZE_T returned);

static bool ends_with(const UNICODE_STRING* path, const UNICODE_STRING* end) {
    UNICODE_STRING tail;

    if (path->Length < end->Length)
        return false;

    tail.Buffer = path->Buffer + ((path->Length - end->Length) / sizeof(WCHAR));
    tail.Length = tail.MaximumLength = end->Length;

    return RtlEqualUnicodeString(&tail, end, true);
}

// Windows can know a file of System32 by its other name in the component store: both are links to one file.
static bool is_windows_folder(const UNICODE_STRING* folder) {
    static const UNICODE_STRING system32 = RTL_CONSTANT_STRING(L"\\Windows\\System32");
    static const UNICODE_STRING store = RTL_CONSTANT_STRING(L"\\Windows\\WinSxS");
    UNICODE_STRING parent = *folder;

    if (ends_with(folder, &system32))
        return true;

    while (parent.Length > 0 && parent.Buffer[(parent.Length / sizeof(WCHAR)) - 1] != '\\') {
        parent.Length -= sizeof(WCHAR);
    }

    if (parent.Length == 0)
        return false;

    parent.Length -= sizeof(WCHAR);

    return ends_with(&parent, &store);
}

static const UNICODE_STRING* find_file(const UNICODE_STRING* path) {
    UNICODE_STRING folder = *path, name;

    while (folder.Length > 0 && folder.Buffer[(folder.Length / sizeof(WCHAR)) - 1] != '\\') {
        folder.Length -= sizeof(WCHAR);
    }

    if (folder.Length == 0)
        return NULL;

    name.Buffer = folder.Buffer + (folder.Length / sizeof(WCHAR));
    name.Length = name.MaximumLength = path->Length - folder.Length;
    folder.Length -= sizeof(WCHAR);

    for (unsigned int i = 0; i < sizeof(needs_ntfs) / sizeof(needs_ntfs[0]); i++) {
        if (RtlEqualUnicodeString(&name, &needs_ntfs[i], true))
            return is_windows_folder(&folder) ? &needs_ntfs[i] : NULL;
    }

    return NULL;
}

static bool is_32bit_program() {
#ifdef _AMD64_
    ULONG_PTR wow64 = 0;

    return NT_SUCCESS(ZwQueryInformationProcess(NtCurrentProcess(), ProcessWow64Information, &wow64, sizeof(wow64), NULL)) && wow64 != 0;
#else
    return false;
#endif
}

// Runs in the program's own thread, without any lock: Windows calls us back for the names.
bool needs_ntfs_name() {
    struct {
        void* frames[MAX_FRAMES];
        UNICODE_STRING path;
        WCHAR buffer[MAX_PATH_BYTES / sizeof(WCHAR)];
    }* work;
    const UNICODE_STRING* found = NULL;
    ULONG count;

    // The walk below can't see through the layer that runs 32-bit programs.
    if (is_32bit_program())
        return true;

    work = ExAllocatePoolWithTag(PagedPool, sizeof(*work), ALLOC_TAG);
    if (!work) {
        ERR("out of memory\n");
        return false;
    }

    count = RtlWalkFrameChain(work->frames, MAX_FRAMES, 1);

    for (ULONG i = 0; i < count && !found; i++) {
        // Files are loaded at multiples of 64 KB, so two addresses in one such block are in the same file.
        if (i > 0 && (ULONG_PTR)work->frames[i] >> 16 == (ULONG_PTR)work->frames[i - 1] >> 16)
            continue;

        if (NT_SUCCESS(ZwQueryVirtualMemory(NtCurrentProcess(), work->frames[i], MemoryMappedFilenameInformation, &work->path,
                                            sizeof(work->path) + sizeof(work->buffer), NULL)))
            found = find_file(&work->path);
    }

    if (found)
        TRACE("answering NTFS to %S\n", found->Buffer);

    ExFreePool(work);

    return found != NULL;
}

// SPDX-License-Identifier: LGPL-3.0-or-later
