/* Copyright (c) Mark Harmstone 2019
 *
 * This file is part of WinBtrfs.
 *
 * WinBtrfs is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Lesser General Public Licence as published by
 * the Free Software Foundation, either version 3 of the Licence, or
 * (at your option) any later version.
 *
 * WinBtrfs is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Lesser General Public Licence for more details.
 *
 * You should have received a copy of the GNU Lesser General Public Licence
 * along with WinBtrfs.  If not, see <http://www.gnu.org/licenses/>. */

#include "btrfs_drv.h"

#ifdef _MSC_VER
#include <ntstrsafe.h>
#endif

extern ERESOURCE pdo_list_lock;
extern LIST_ENTRY pdo_list;
extern ERESOURCE boot_lock;
extern PDRIVER_OBJECT drvobj;
extern PDEVICE_OBJECT busobj;

uint8_t boot_uuid[BTRFS_UUID_SIZE]; // initialized to 0
uint64_t boot_subvol = 0;
bool boot_from_partition = false; // the boot loader gave Windows its partition's name, see read_boot_note

// Not in any headers? Windbg knows about it though.
#define DOE_START_PENDING 0x10

// Just as much as we need - the version in mingw is truncated still further
typedef struct {
    CSHORT Type;
    USHORT Size;
    PDEVICE_OBJECT DeviceObject;
    ULONG PowerFlags;
    void* Dope;
    ULONG ExtensionFlags;
} DEVOBJ_EXTENSION2;

// Microsoft's boot loader names the boot volume by its partition, such as \\ArcName\\multi(0)disk(0)rdisk(0)partition(3).
// Our own loader ran before it and left a note in the firmware's memory: the volume's id, and the subvolume. The
// partition's name then has to lead to our volume device. The kernel names partitions later than this, and keeps the
// names that exist, so the name is taken now. It leads nowhere, and the kernel waits, until report_boot_volume.
static UNICODE_STRING boot_partition_name;

static bool read_boot_note(UNICODE_STRING* partition_name) {
    static const WCHAR prefix[] = L"\\ArcName\\btrfs(";
    static const GUID guid = { 0x6d0a7f15, 0x2b43, 0x4c9e, { 0x8f, 0x61, 0x0e, 0x57, 0xb2, 0x94, 0xd8, 0x3c } };

    NTSTATUS Status;
    UNICODE_STRING name, func, volume_name;
    NTSTATUS (__stdcall *get_variable)(PUNICODE_STRING, LPGUID, PVOID, PULONG, PULONG);
    WCHAR buf[(sizeof(prefix) / sizeof(WCHAR)) - 1 + 37];
    WCHAR* w;
    struct {
        uint8_t uuid[BTRFS_UUID_SIZE];
        uint64_t subvol;
    } note;
    ULONG len = sizeof(note);

    RtlInitUnicodeString(&func, L"ExGetFirmwareEnvironmentVariable");
    get_variable = MmGetSystemRoutineAddress(&func);

    if (!get_variable)
        return false;

    RtlInitUnicodeString(&name, L"WindowsOnBtrfsVolume");

    Status = get_variable(&name, (LPGUID)&guid, &note, &len, NULL);
    if (!NT_SUCCESS(Status) || len != sizeof(note)) {
        WARN("no note from the boot loader (%08lx)\n", Status);
        return false;
    }

    RtlCopyMemory(buf, prefix, sizeof(prefix) - sizeof(WCHAR));
    w = &buf[(sizeof(prefix) / sizeof(WCHAR)) - 1];

    for (unsigned int i = 0; i < BTRFS_UUID_SIZE; i++) {
        *w = hex_digit(note.uuid[i] >> 4); w++;
        *w = hex_digit(note.uuid[i] & 0xf); w++;

        if (i == 3 || i == 5 || i == 7 || i == 9) {
            *w = L'-';
            w++;
        }
    }

    *w = L')';

    volume_name.Buffer = buf;
    volume_name.Length = volume_name.MaximumLength = sizeof(buf);

    Status = IoCreateSymbolicLink(partition_name, &volume_name);
    if (!NT_SUCCESS(Status)) {
        ERR("IoCreateSymbolicLink returned %08lx\n", Status);
        return false;
    }

    RtlCopyMemory(boot_uuid, note.uuid, BTRFS_UUID_SIZE);
    boot_subvol = note.subvol;
    boot_from_partition = true;

    return true;
}

static bool get_system_root() {
    NTSTATUS Status;
    HANDLE h;
    UNICODE_STRING us, target;
    OBJECT_ATTRIBUTES objatt;
    ULONG retlen = 0;
    bool second_time = false;

    static const WCHAR system_root[] = L"\\SystemRoot";
    static const WCHAR boot_device[] = L"\\Device\\BootDevice";
    static const WCHAR arc_prefix[] = L"\\ArcName\\";
    static const WCHAR arc_btrfs_prefix[] = L"\\ArcName\\btrfs(";

    us.Buffer = (WCHAR*)system_root;
    us.Length = us.MaximumLength = sizeof(system_root) - sizeof(WCHAR);

    InitializeObjectAttributes(&objatt, &us, OBJ_CASE_INSENSITIVE | OBJ_KERNEL_HANDLE, NULL, NULL);

    while (true) {
        Status = ZwOpenSymbolicLinkObject(&h, GENERIC_READ, &objatt);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwOpenSymbolicLinkObject returned %08lx\n", Status);
            return false;
        }

        target.Length = target.MaximumLength = 0;

        Status = ZwQuerySymbolicLinkObject(h, &target, &retlen);
        if (Status != STATUS_BUFFER_TOO_SMALL) {
            ERR("ZwQuerySymbolicLinkObject returned %08lx\n", Status);
            NtClose(h);
            return false;
        }

        if (retlen == 0) {
            NtClose(h);
            return false;
        }

        target.Buffer = ExAllocatePoolWithTag(NonPagedPool, retlen, ALLOC_TAG);
        if (!target.Buffer) {
            ERR("out of memory\n");
            NtClose(h);
            return false;
        }

        target.Length = target.MaximumLength = (USHORT)retlen;

        Status = ZwQuerySymbolicLinkObject(h, &target, NULL);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwQuerySymbolicLinkObject returned %08lx\n", Status);
            NtClose(h);
            ExFreePool(target.Buffer);
            return false;
        }

        NtClose(h);

        if (second_time) {
            TRACE("boot device is %.*S\n", (int)(target.Length / sizeof(WCHAR)), target.Buffer);
        } else {
            TRACE("system root is %.*S\n", (int)(target.Length / sizeof(WCHAR)), target.Buffer);
        }

        if (!second_time && target.Length >= sizeof(boot_device) - sizeof(WCHAR) &&
            RtlCompareMemory(target.Buffer, boot_device, sizeof(boot_device) - sizeof(WCHAR)) == sizeof(boot_device) - sizeof(WCHAR)) {
            ExFreePool(target.Buffer);

            us.Buffer = (WCHAR*)boot_device;
            us.Length = us.MaximumLength = sizeof(boot_device) - sizeof(WCHAR);

            second_time = true;
        } else
            break;
    }

    if (target.Length >= sizeof(arc_btrfs_prefix) - sizeof(WCHAR) &&
        RtlCompareMemory(target.Buffer, arc_btrfs_prefix, sizeof(arc_btrfs_prefix) - sizeof(WCHAR)) == sizeof(arc_btrfs_prefix) - sizeof(WCHAR)) {
        WCHAR* s = &target.Buffer[(sizeof(arc_btrfs_prefix) / sizeof(WCHAR)) - 1];

        for (unsigned int i = 0; i < 16; i++) {
            if (*s >= '0' && *s <= '9')
                boot_uuid[i] = (*s - '0') << 4;
            else if (*s >= 'a' && *s <= 'f')
                boot_uuid[i] = (*s - 'a' + 0xa) << 4;
            else if (*s >= 'A' && *s <= 'F')
                boot_uuid[i] = (*s - 'A' + 0xa) << 4;
            else {
                ExFreePool(target.Buffer);
                return false;
            }

            s++;

            if (*s >= '0' && *s <= '9')
                boot_uuid[i] |= *s - '0';
            else if (*s >= 'a' && *s <= 'f')
                boot_uuid[i] |= *s - 'a' + 0xa;
            else if (*s >= 'A' && *s <= 'F')
                boot_uuid[i] |= *s - 'A' + 0xa;
            else {
                ExFreePool(target.Buffer);
                return false;
            }

            s++;

            if (i == 3 || i == 5 || i == 7 || i == 9) {
                if (*s != '-') {
                    ExFreePool(target.Buffer);
                    return false;
                }

                s++;
            }
        }

        if (*s != ')') {
            ExFreePool(target.Buffer);
            return false;
        }

        ExFreePool(target.Buffer);

        return true;
    }

    if (boot_from_partition) {
        ExFreePool(target.Buffer);
        return true;
    }

    if (target.Length > sizeof(arc_prefix) - sizeof(WCHAR) &&
        RtlCompareMemory(target.Buffer, arc_prefix, sizeof(arc_prefix) - sizeof(WCHAR)) == sizeof(arc_prefix) - sizeof(WCHAR) &&
        read_boot_note(&target)) {
        boot_partition_name = target;
        return true;
    }

    ExFreePool(target.Buffer);

    return false;
}

static void mountmgr_notification(uint8_t* uuid) {
    UNICODE_STRING mmdevpath;
    NTSTATUS Status;
    PFILE_OBJECT FileObject;
    PDEVICE_OBJECT mountmgr;
    ULONG mmtnlen;
    MOUNTMGR_TARGET_NAME* mmtn;
    WCHAR* w;

    RtlInitUnicodeString(&mmdevpath, MOUNTMGR_DEVICE_NAME);
    Status = IoGetDeviceObjectPointer(&mmdevpath, FILE_READ_ATTRIBUTES, &FileObject, &mountmgr);
    if (!NT_SUCCESS(Status)) {
        ERR("IoGetDeviceObjectPointer returned %08lx\n", Status);
        return;
    }

    mmtnlen = offsetof(MOUNTMGR_TARGET_NAME, DeviceName[0]) + sizeof(BTRFS_VOLUME_PREFIX) + (36 * sizeof(WCHAR));

    mmtn = ExAllocatePoolWithTag(NonPagedPool, mmtnlen, ALLOC_TAG);
    if (!mmtn) {
        ERR("out of memory\n");
        return;
    }

    mmtn->DeviceNameLength = sizeof(BTRFS_VOLUME_PREFIX) + (36 * sizeof(WCHAR));

    RtlCopyMemory(mmtn->DeviceName, BTRFS_VOLUME_PREFIX, sizeof(BTRFS_VOLUME_PREFIX) - sizeof(WCHAR));

    w = &mmtn->DeviceName[(sizeof(BTRFS_VOLUME_PREFIX) / sizeof(WCHAR)) - 1];

    for (unsigned int i = 0; i < 16; i++) {
        *w = hex_digit(uuid[i] >> 4); w++;
        *w = hex_digit(uuid[i] & 0xf); w++;

        if (i == 3 || i == 5 || i == 7 || i == 9) {
            *w = L'-';
            w++;
        }
    }

    *w = L'}';

    Status = dev_ioctl(mountmgr, IOCTL_MOUNTMGR_VOLUME_ARRIVAL_NOTIFICATION, mmtn, mmtnlen, NULL, 0, false, NULL);
    if (!NT_SUCCESS(Status)) {
        ERR("IOCTL_MOUNTMGR_VOLUME_ARRIVAL_NOTIFICATION returned %08lx\n", Status);
        ExFreePool(mmtn);
        return;
    }

    ExFreePool(mmtn);
}

static PDEVICE_OBJECT marked_partition = NULL;

// Windows marks the partition that Microsoft's loader started from. The mark belongs to our volume device.
void unmark_boot_partition(PDEVICE_OBJECT device) {
    if (boot_from_partition && device->DriverObject != drvobj && device->Flags & DO_SYSTEM_BOOT_PARTITION) {
        device->Flags &= ~DO_SYSTEM_BOOT_PARTITION;
        marked_partition = device;
    }
}

// True once, for the partition that had the mark.
bool boot_partition_needs_rearrival(PDEVICE_OBJECT device) {
    static LONG done = 0;
    PDEVICE_OBJECT base;
    bool marked;

    if (!boot_from_partition || done)
        return false;

    base = IoGetDeviceAttachmentBaseRef(device);
    unmark_boot_partition(base);
    marked = base == marked_partition;
    ObDereferenceObject(base);

    // Two partitions can arrive at the same moment.
    return marked && InterlockedExchange(&done, 1) == 0;
}

static void check_boot_options() {
    NTSTATUS Status;
    WCHAR* s;

    static const WCHAR pathw[] = L"\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Control";
    static const WCHAR namew[] = L"SystemStartOptions";
    static const WCHAR subvol[] = L"SUBVOL=";

    try {
        HANDLE control;
        OBJECT_ATTRIBUTES oa;
        UNICODE_STRING path;
        ULONG kvfilen = sizeof(KEY_VALUE_FULL_INFORMATION) - sizeof(WCHAR) + (255 * sizeof(WCHAR));
        KEY_VALUE_FULL_INFORMATION* kvfi;
        UNICODE_STRING name;
        WCHAR* options;

        path.Buffer = (WCHAR*)pathw;
        path.Length = path.MaximumLength = sizeof(pathw) - sizeof(WCHAR);

        InitializeObjectAttributes(&oa, &path, OBJ_CASE_INSENSITIVE | OBJ_KERNEL_HANDLE, NULL, NULL);

        Status = ZwOpenKey(&control, KEY_QUERY_VALUE, &oa);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwOpenKey returned %08lx\n", Status);
            return;
        }

        // FIXME - don't fail if value too long (can we query for the length?)

        kvfi = ExAllocatePoolWithTag(PagedPool, kvfilen, ALLOC_TAG);
        if (!kvfi) {
            ERR("out of memory\n");
            NtClose(control);
            return;
        }

        name.Buffer = (WCHAR*)namew;
        name.Length = name.MaximumLength = sizeof(namew) - sizeof(WCHAR);

        Status = ZwQueryValueKey(control, &name, KeyValueFullInformation, kvfi,
                                 kvfilen, &kvfilen);
        if (!NT_SUCCESS(Status)) {
            ERR("ZwQueryValueKey returned %08lx\n", Status);
            NtClose(control);
            return;
        }

        NtClose(control);

        options = (WCHAR*)((uint8_t*)kvfi + kvfi->DataOffset);
        options[kvfi->DataLength / sizeof(WCHAR)] = 0; // FIXME - make sure buffer long enough to allow this

        s = wcsstr(options, subvol);

        if (!s)
            return;

        s += (sizeof(subvol) / sizeof(WCHAR)) - 1;

        boot_subvol = 0;

        while (true) {
            if (*s >= '0' && *s <= '9') {
                boot_subvol <<= 4;
                boot_subvol |= *s - '0';
            } else if (*s >= 'a' && *s <= 'f') {
                boot_subvol <<= 4;
                boot_subvol |= *s - 'a' + 0xa;
            } else if (*s >= 'A' && *s <= 'F') {
                boot_subvol <<= 4;
                boot_subvol |= *s - 'A' + 0xa;
            } else
                break;

            s++;
        }
    } except (EXCEPTION_EXECUTE_HANDLER) {
        return;
    }

    if (boot_subvol != 0) {
        TRACE("passed subvol %I64x in boot options\n", boot_subvol);
    }
}

// Windows refuses every open on a device that it knows but has not started yet. So the boot volume is reported
// and started first. Only then does it get the names that lead to it: the ARC name, which the kernel waits for,
// and after that the mount manager's.
static void report_boot_volume(pdo_device_extension* pdode) {
    bus_device_extension* bde = busobj->DeviceExtension;
    LARGE_INTEGER timeout;
    UNICODE_STRING arc_name;
    WCHAR* w;

    static const WCHAR prefix[] = L"\\ArcName\\btrfs(";

    WCHAR name[(sizeof(prefix) / sizeof(WCHAR)) - 1 + 37];

    pdode->dont_report = false;
    IoInvalidateDeviceRelations(bde->buspdo, BusRelations);

    timeout.QuadPart = -10 * 10000000ll;

    if (KeWaitForSingleObject(&pdode->pnp_started, Executive, KernelMode, false, &timeout) == STATUS_TIMEOUT)
        ERR("Plug and Play did not start the boot volume in 10 seconds\n");

    RtlCopyMemory(name, prefix, sizeof(prefix) - sizeof(WCHAR));
    w = &name[(sizeof(prefix) / sizeof(WCHAR)) - 1];

    for (unsigned int i = 0; i < 16; i++) {
        *w = hex_digit(pdode->uuid[i] >> 4); w++;
        *w = hex_digit(pdode->uuid[i] & 0xf); w++;

        if (i == 3 || i == 5 || i == 7 || i == 9) {
            *w = L'-';
            w++;
        }
    }

    *w = L')';

    // Straight to the device: the mount manager only follows one name, and finds no drive letter otherwise.
    if (boot_from_partition) {
        IoDeleteSymbolicLink(&boot_partition_name);

        if (!NT_SUCCESS(IoCreateSymbolicLink(&boot_partition_name, &pdode->vde->name)))
            ERR("the boot partition's name does not lead to the boot volume\n");
    }

    arc_name.Buffer = name;
    arc_name.Length = arc_name.MaximumLength = sizeof(name);

    if (!NT_SUCCESS(IoCreateSymbolicLink(&arc_name, &pdode->vde->name)))
        WARN("IoCreateSymbolicLink failed\n");
}

void boot_add_device(DEVICE_OBJECT* pdo) {
    pdo_device_extension* pdode = pdo->DeviceExtension;

    AddDevice(drvobj, pdo);

    if (pdode->volume_is_pdo) {
        if (pdode->vde)
            report_boot_volume(pdode);
    } else {
        // To stop Windows sneakily setting DOE_START_PENDING
        pdode->dont_report = true;

        if (pdo->DeviceObjectExtension) {
            ((DEVOBJ_EXTENSION2*)pdo->DeviceObjectExtension)->ExtensionFlags &= ~DOE_START_PENDING;

            if (pdode && pdode->vde && pdode->vde->device)
                ((DEVOBJ_EXTENSION2*)pdode->vde->device->DeviceObjectExtension)->ExtensionFlags &= ~DOE_START_PENDING;
        }
    }

    mountmgr_notification(pdode->uuid);
}

void check_system_root() {
    LIST_ENTRY* le;
    PDEVICE_OBJECT pdo_to_add = NULL;

    TRACE("()\n");

    // wait for any PNP notifications in progress to finish
    ExAcquireResourceExclusiveLite(&boot_lock, TRUE);
    ExReleaseResourceLite(&boot_lock);

    if (!get_system_root())
        return;

    ExAcquireResourceSharedLite(&pdo_list_lock, true);

    le = pdo_list.Flink;
    while (le != &pdo_list) {
        pdo_device_extension* pdode = CONTAINING_RECORD(le, pdo_device_extension, list_entry);

        if (RtlCompareMemory(&pdode->uuid, &boot_uuid, BTRFS_UUID_SIZE) == BTRFS_UUID_SIZE) {
            if (!pdode->vde)
                pdo_to_add = pdode->pdo;
            else if (pdode->vde->device && !(pdode->vde->device->Flags & DO_SYSTEM_BOOT_PARTITION)) { // AddDevice has beaten us to it
                NTSTATUS Status;

                pdode->vde->device->Flags |= DO_SYSTEM_BOOT_PARTITION;
                pdode->pdo->Flags |= DO_SYSTEM_BOOT_PARTITION;

                Status = IoSetDeviceInterfaceState(&pdode->vde->bus_name, false);
                if (!NT_SUCCESS(Status))
                    ERR("IoSetDeviceInterfaceState returned %08lx\n", Status);

                Status = IoSetDeviceInterfaceState(&pdode->vde->bus_name, true);
                if (!NT_SUCCESS(Status))
                    ERR("IoSetDeviceInterfaceState returned %08lx\n", Status);
            }

            break;
        }

        le = le->Flink;
    }

    ExReleaseResourceLite(&pdo_list_lock);

    check_boot_options();

    // If our FS depends on volumes that aren't there when we do our IoRegisterPlugPlayNotification calls
    // in DriverEntry, bus_query_device_relations won't get called until it's too late. We need to do our
    // own call to AddDevice here as a result. We need to clear the DOE_START_PENDING bits, or NtOpenFile
    // will return STATUS_NO_SUCH_DEVICE.
    if (pdo_to_add)
        boot_add_device(pdo_to_add);
}
