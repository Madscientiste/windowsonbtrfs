/* Takes a snapshot of C: that the boot menu can start.
 * Usage: snapshot.exe [LABEL]     such as: snapshot.exe "Before the driver update"
 *        snapshot.exe -n NAME     sets the whole name instead (for tests)
 *        snapshot.exe --keep      makes the Windows that runs now the normal one (as administrator)
 * The snapshot is read-only. Starting it runs a copy, so it never changes.
 * The snapshot is C:\Snapshots\<date> <time> <label>. Build it with build.sh. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <winioctl.h>
#include <winternl.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <wchar.h>

#define FSCTL_BTRFS_CREATE_SNAPSHOT CTL_CODE(FILE_DEVICE_UNKNOWN, 0x82b, METHOD_IN_DIRECT, FILE_ANY_ACCESS)
#define FSCTL_BTRFS_SET_DEFAULT_SUBVOL CTL_CODE(FILE_DEVICE_UNKNOWN, 0x8a0, METHOD_BUFFERED, FILE_ANY_ACCESS)

typedef struct {
    HANDLE subvol;
    BOOL readonly;
    BOOL posix;
    USHORT namelen;
    WCHAR name[128];
} create_snapshot;

NTSTATUS NTAPI NtFsControlFile(HANDLE, HANDLE, PIO_APC_ROUTINE, PVOID, PIO_STATUS_BLOCK, ULONG, PVOID, ULONG, PVOID, ULONG);

static HANDLE open_dir(const wchar_t* path, DWORD access) {
    HANDLE h = CreateFileW(path, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING,
                           FILE_FLAG_BACKUP_SEMANTICS, NULL);

    if (h == INVALID_HANDLE_VALUE) {
        fwprintf(stderr, L"cannot open %ls: error %lu\n", path, GetLastError());
        exit(1);
    }

    return h;
}

static void enable(const wchar_t* privilege) {
    HANDLE token;
    TOKEN_PRIVILEGES tp = { 1, { { { 0 }, SE_PRIVILEGE_ENABLED } } };

    if (OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &token) &&
        LookupPrivilegeValueW(NULL, privilege, &tp.Privileges[0].Luid))
        AdjustTokenPrivileges(token, FALSE, &tp, 0, NULL, NULL);
}

static int keep(void) {
    IO_STATUS_BLOCK iosb;

    enable(L"SeManageVolumePrivilege");

    NTSTATUS status = NtFsControlFile(open_dir(L"C:\\", FILE_TRAVERSE), NULL, NULL, NULL, &iosb,
                                      FSCTL_BTRFS_SET_DEFAULT_SUBVOL, NULL, 0, NULL, 0);

    if (status < 0) {
        fwprintf(stderr, L"not kept: status %08lx\n", status);
        return 1;
    }

    wprintf(L"kept\n");
    return 0;
}

int wmain(int argc, wchar_t** argv) {
    create_snapshot cs = { 0 };
    IO_STATUS_BLOCK iosb;
    SYSTEMTIME now;
    int len;

    if (argc == 2 && !wcscmp(argv[1], L"--keep"))
        return keep();

    GetLocalTime(&now);

    if (argc > 2 && !wcscmp(argv[1], L"-n"))
        len = _snwprintf(cs.name, 127, L"%ls", argv[2]);
    else
        len = _snwprintf(cs.name, 127, L"%04u-%02u-%02u %02u.%02u%ls%ls", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute,
                         argc > 1 ? L" " : L"", argc > 1 ? argv[1] : L"");

    if (len < 0) {
        fwprintf(stderr, L"the label is too long\n");
        return 1;
    }

    // The driver lets only the owner of C:, or Linux's root, take a snapshot of it. This privilege stands for root.
    enable(L"SeRestorePrivilege");
    CreateDirectoryW(L"C:\\Snapshots", NULL);
    cs.subvol = open_dir(L"C:\\", FILE_TRAVERSE);
    cs.readonly = TRUE;
    cs.namelen = len * sizeof(WCHAR);

    NTSTATUS status = NtFsControlFile(open_dir(L"C:\\Snapshots", FILE_ADD_SUBDIRECTORY), NULL, NULL, NULL, &iosb,
                                      FSCTL_BTRFS_CREATE_SNAPSHOT, &cs, offsetof(create_snapshot, name) + cs.namelen, NULL, 0);

    if (status < 0) {
        fwprintf(stderr, L"no snapshot: status %08lx\n", status);
        return 1;
    }

    wprintf(L"C:\\Snapshots\\%ls\n", cs.name);
    return 0;
}
