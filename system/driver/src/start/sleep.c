/* Sleep and hibernation.
 *
 * While Windows sleeps, another system can change the disk. Windows then wakes up with an old idea
 * of what is where, and its first write would destroy data. So no write leaves the driver from the
 * moment Windows goes to sleep until the disk has proven to be as we left it.
 *
 * A volume that Windows may let go of, such as a data disk that Linux shares, is saved as far as it can be before
 * sleep. When another system changed its disk, Windows drops it and reads it again. Anything else that changed means
 * a restart. */

#include "btrfs_drv.h"

#ifndef _MSC_VER
DECLSPEC_IMPORT void __stdcall HalReturnToFirmware(ULONG Action);
#define HalRebootRoutine 3
#endif

extern LIST_ENTRY VcbList;
extern PDRIVER_OBJECT drvobj;
extern ERESOURCE global_loading_lock;

#define WAIT_STEP_MS 10
#define STEPS_PER_MINUTE 6000
#define READ_TRIES 50
#define READ_STEP_MS 200
#define SAVE_TRIES 50
#define SAVE_STEP_MS 20

static KSPIN_LOCK sleep_lock;
static KEVENT awake;
static LONG asleep;  // set until the disks are checked
static LONG naps;
static LONG noted; // the boot loader has its note about this sleep
static ULONGLONG slept_before;
static bool checking, check_again;
static LONG writers;
static PIO_WORKITEM check_item;
static KMUTEX save_lock; // also keeps uninit from freeing a volume during the save
static LIST_ENTRY mounting; // volumes that a mount may write to before they join VcbList
static PDEVICE_OBJECT dead_end; // refuses all it gets: it takes the place of a disk that changed during sleep

typedef struct {
    uint32_t type; // VCB_TYPE_WATCHER
    PDEVICE_OBJECT lower;
    PIO_WORKITEM drain_item;
    PIRP sleep_irp;
    bool hibernates;
} watcher_extension;

static PDRIVER_DISPATCH real_dispatch[IRP_MJ_MAXIMUM_FUNCTION + 1];
static KMUTEX watcher_lock;

static void wait_ms(ULONG ms) {
    LARGE_INTEGER time;

    time.QuadPart = -10000ll * ms;
    KeDelayExecutionThread(KernelMode, false, &time);
}

static void wake_up(void);

// How long the computer has slept since it started.
static ULONGLONG time_slept(void) {
    ULONGLONG unbiased = KeQueryUnbiasedInterruptTime();

    return KeQueryInterruptTime() - unbiased;
}

LONG sleep_count(void) {
    return InterlockedCompareExchange(&naps, 0, 0);
}

// The number of sleeps so far, read while Windows is awake: one that has begun counts.
LONG awake_count(void) {
    LONG nap;

    begin_disk_write();
    nap = sleep_count();
    end_disk_write();

    return nap;
}

// Goes around each group of writes, from sending them to their end. Must not be nested.
void begin_disk_write(void) {
    while (true) {
        InterlockedIncrement(&writers);

        if (InterlockedCompareExchange(&asleep, 0, 0) == 0)
            return;

        InterlockedDecrement(&writers);

        // The caller may hold a lock that another driver needs before Windows gets to wake our disk up.
        // So look at the clock too: it only shows more sleep once the computer is running again.
        LARGE_INTEGER second;
        second.QuadPart = -10000000;

        if (KeWaitForSingleObject(&awake, Executive, KernelMode, false, &second) == STATUS_TIMEOUT &&
            time_slept() > slept_before + 5000000)
            wake_up();
    }
}

void end_disk_write(void) {
    InterlockedDecrement(&writers);
}

bool is_gone(NTSTATUS Status) {
    return Status == STATUS_NO_SUCH_DEVICE || Status == STATUS_DEVICE_DOES_NOT_EXIST || Status == STATUS_DELETE_PENDING ||
           Status == STATUS_DEVICE_NOT_CONNECTED || Status == STATUS_DEVICE_REMOVED || Status == STATUS_NO_MEDIA_IN_DEVICE;
}

// The checksum covers the whole superblock, and each mount for writing changes it.
static NTSTATUS read_csum(PDEVICE_OBJECT devobj, PFILE_OBJECT fileobj, uint8_t* csum) {
    NTSTATUS Status;
    struct btrfs_super_block* sb;
    ULONG to_read = (ULONG)sector_align(sizeof(struct btrfs_super_block), max(devobj->SectorSize, 1));

    sb = ExAllocatePoolWithTag(NonPagedPool, to_read, ALLOC_TAG);
    if (!sb)
        return STATUS_INSUFFICIENT_RESOURCES;

    Status = sync_read_phys(devobj, fileobj, superblock_addrs[0], to_read, (PUCHAR)sb, true);
    if (NT_SUCCESS(Status))
        RtlCopyMemory(csum, sb->csum, sizeof(sb->csum));

    ExFreePool(sb);

    return Status;
}

void remember_superblock(device* dev) {
    NTSTATUS Status = read_csum(dev->devobj, dev->fileobj, dev->written_csum);

    if (!NT_SUCCESS(Status)) {
        ERR("could not read the superblock: %08lx\n", Status);
        RtlZeroMemory(dev->written_csum, sizeof(dev->written_csum));
    }
}

static bool same_as_before(PDEVICE_OBJECT devobj, device* dev) {
    NTSTATUS Status = STATUS_SUCCESS;
    uint8_t csum[sizeof(dev->written_csum)];

    // The disk itself is still waking up.
    for (unsigned int i = 0; i < READ_TRIES; i++) {
        Status = read_csum(devobj, dev->fileobj, csum);

        if (NT_SUCCESS(Status))
            return RtlCompareMemory(csum, dev->written_csum, sizeof(csum)) == sizeof(csum);

        // Somebody unplugged the disk. Nothing can be written to it any more.
        if (is_gone(Status))
            return true;

        wait_ms(READ_STEP_MS);
    }

    ERR("could not read the superblock after waking up: %08lx\n", Status);

    return false;
}

// Windows can read such a volume again. If it writes to it, it saved what it could just before sleep.
static bool can_drop(device_extension* Vcb) {
    return !Vcb->disallow_dismount && Vcb->page_file_count == 0 && dead_end &&
           RtlCompareMemory(Vcb->superblock.fsid, boot_uuid, BTRFS_UUID_SIZE) != BTRFS_UUID_SIZE;
}

// A write looks its disk up only once it may go, after sleep. So one that waited goes to dead_end too.
PDEVICE_OBJECT disk_for_write(device* dev, PDEVICE_OBJECT devobj) {
    return dev->devobj == dead_end ? dead_end : devobj;
}

// What the volume still has in memory is older than the disk, so none of it may reach the disk.
static void cut_off(device_extension* Vcb) {
    Vcb->failed = true;
    Vcb->readonly = true;

    for (LIST_ENTRY* le = Vcb->devices.Flink; le != &Vcb->devices; le = le->Flink) {
        device* dev = CONTAINING_RECORD(le, device, list_entry);

        if (dev->devobj)
            dev->devobj = dead_end;
    }
}

void lock_saving(void) {
    KeWaitForSingleObject(&save_lock, Executive, KernelMode, false, NULL);
}

void unlock_saving(void) {
    KeReleaseMutex(&save_lock, false);
}

// A mount that read the superblock before a sleep has an old idea of the disk.
void watch_mount(device_extension* Vcb, LONG nap) {
    KIRQL irql;

    begin_disk_write();
    KeAcquireSpinLock(&sleep_lock, &irql); // two mounts can run at once
    InsertTailList(&mounting, &Vcb->mounting_entry);
    KeReleaseSpinLock(&sleep_lock, irql);

    if (nap != sleep_count())
        Vcb->readonly = true;

    end_disk_write();
}

// Between begin_disk_write and end_disk_write: the check after sleep reads the list without a lock.
void unwatch_mount(device_extension* Vcb) {
    KIRQL irql;

    if (!Vcb->mounting_entry.Flink)
        return;

    KeAcquireSpinLock(&sleep_lock, &irql);
    RemoveEntryList(&Vcb->mounting_entry);
    KeReleaseSpinLock(&sleep_lock, irql);
    Vcb->mounting_entry.Flink = NULL;
}

// Only tries for the locks: their owner may wait for this save, in uninit.
static void save_volumes(void) {
    FsRtlEnterFileSystem();
    ExAcquireSharedStarveExclusive(&global_loading_lock, true);

    for (LIST_ENTRY* le = VcbList.Flink; le != &VcbList; le = le->Flink) {
        device_extension* Vcb = CONTAINING_RECORD(le, device_extension, list_entry);
        NTSTATUS Status;

        if (Vcb->readonly || Vcb->stale || Vcb->removing || Vcb->locked || !can_drop(Vcb))
            continue;

        unsigned int tries = 0;

        while (!ExAcquireResourceExclusiveLite(&Vcb->tree_lock, false) && tries++ < SAVE_TRIES)
            wait_ms(SAVE_STEP_MS);

        if (tries > SAVE_TRIES) {
            ERR("the volume was busy, so it was not saved before sleep\n");
            continue;
        }

        // A dismount may have come in between.
        if (Vcb->removing) {
            ExReleaseResourceLite(&Vcb->tree_lock);
            continue;
        }

        flush_fcb_caches(Vcb);
        Status = do_flush(Vcb);
        ExReleaseResourceLite(&Vcb->tree_lock);

        if (!NT_SUCCESS(Status))
            ERR("could not save a volume before sleep: %08lx\n", Status);
    }

    ExReleaseResourceLite(&global_loading_lock);
    FsRtlExitFileSystem();
}

static bool disk_changed(device_extension* Vcb) {
    for (LIST_ENTRY* le = Vcb->devices.Flink; le != &Vcb->devices; le = le->Flink) {
        device* dev = CONTAINING_RECORD(le, device, list_entry);
        PDEVICE_OBJECT devobj = dev->devobj; // becomes NULL when somebody unplugs the disk
        bool same;

        if (devobj == dead_end)
            return true;

        if (!devobj)
            continue;

        ObReferenceObject(devobj);
        same = same_as_before(devobj, dev);
        ObDereferenceObject(devobj);

        if (!same)
            return true;
    }

    return false;
}

// Until the volume is gone, its trees in memory describe the disk as it was before sleep.
static void drop_stale(device_extension* Vcb) {
    PDEVICE_OBJECT devobj = Vcb->devobj;
    NTSTATUS Status;

    // When it is already going, its last close does the rest.
    if (Vcb->removing)
        ExFreePool(Vcb->stale_vpb);
    else {
        Status = FsRtlNotifyVolumeEvent(Vcb->root_file, FSRTL_VOLUME_DISMOUNT);
        if (!NT_SUCCESS(Status))
            WARN("FsRtlNotifyVolumeEvent returned %08lx\n", Status);

        Status = drop_volume(Vcb, Vcb->stale_vpb, NULL);
        if (!NT_SUCCESS(Status))
            ERR("drop_volume returned %08lx\n", Status);
    }

    if (InterlockedDecrement(&Vcb->open_files) == 0 && Vcb->removing)
        uninit(Vcb);

    ObDereferenceObject(devobj);
}

// Takes no locks: their owners may be waiting for this to finish. The lists of volumes and disks only
// change between begin_disk_write and end_disk_write, so they stay the same during the check.
_Function_class_(IO_WORKITEM_ROUTINE)
static void __stdcall check_disks(PDEVICE_OBJECT DeviceObject, PVOID con) {
    device_extension* stale = NULL;
    bool done;

    UNUSED(DeviceObject);
    UNUSED(con);

#ifdef CRASH_ON_WAKE // for tests/crash-dump/test.sh
    KeBugCheckEx(0xE2, 0, 0, 0, 0); // the code of a crash that a person asked for
#endif

    do {
        LONG nap = naps;
        KIRQL irql;

        for (LIST_ENTRY* le = VcbList.Flink; le != &VcbList; le = le->Flink) {
            device_extension* Vcb = CONTAINING_RECORD(le, device_extension, list_entry);

            if (Vcb->stale || !disk_changed(Vcb))
                continue;

            if (can_drop(Vcb))
                Vcb->stale_vpb = ExAllocatePoolWithTag(NonPagedPool, sizeof(VPB), ALLOC_TAG);

            if (!Vcb->stale_vpb) {
                ERR("another system changed the disk during sleep, restarting\n");

                // Not a bugcheck: that writes a dump to where the page file used to be.
                HalReturnToFirmware(HalRebootRoutine);
            }

            ERR("another system changed a disk during sleep, reading it again\n");
            cut_off(Vcb);
            ObReferenceObject(Vcb->devobj);
            InterlockedIncrement(&Vcb->open_files); // so that nobody else tears it down
            Vcb->stale = true;
            Vcb->next_stale = stale;
            stale = Vcb;
        }

        // The mount goes on, but it reads and writes nothing more. A new mount reads the disk again.
        for (LIST_ENTRY* le = mounting.Flink; le != &mounting; le = le->Flink) {
            device_extension* Vcb = CONTAINING_RECORD(le, device_extension, mounting_entry);

            if (disk_changed(Vcb)) {
                ERR("another system changed a disk during sleep, while it was mounted\n");
                cut_off(Vcb);
            }
        }

        KeAcquireSpinLock(&sleep_lock, &irql);

        if (nap == naps) {
            InterlockedExchange(&asleep, 0);
            KeSetEvent(&awake, 0, false);
        }

        // Windows went back to sleep during the check.
        done = nap == naps || !check_again;
        checking = !done;
        check_again = false;

        KeReleaseSpinLock(&sleep_lock, irql);
    } while (!done);

    // This takes locks, so it has to come after the check.
    FsRtlEnterFileSystem();

    while (stale) {
        device_extension* next = stale->next_stale;

        drop_stale(stale);
        stale = next;
    }

    FsRtlExitFileSystem();
}

static void close_gate(void) {
    KIRQL irql;

    // Once the gate is closed, a save would wait for the end of sleep. So only the first device saves.
    lock_saving();

    if (InterlockedCompareExchange(&asleep, 0, 0) == 0) {
        InterlockedExchange(&noted, 0);
        save_volumes();
    }

    KeAcquireSpinLock(&sleep_lock, &irql);
    naps++;
    check_again = false; // an older wake-up must not open the gate
    slept_before = time_slept();
    KeClearEvent(&awake);
    InterlockedExchange(&asleep, 1);
    KeReleaseSpinLock(&sleep_lock, irql);

    unlock_saving();
}

// A write that the disk holds back would otherwise go out before the check. So this has no limit: when a disk never
// answers, Windows itself gives up after ten minutes, with the error DRIVER_POWER_STATE_FAILURE. The disk is then as
// after a power cut, which is safe.
static void drain_writes(void) {
    for (unsigned int i = 1; InterlockedCompareExchange(&writers, 0, 0) != 0; i++) {
        wait_ms(WAIT_STEP_MS);

        if (i % STEPS_PER_MINUTE == 0)
            ERR("waiting with sleep for %li writes\n", writers);
    }
}

static void stop_writes(bool hibernates) {
    close_gate();
    drain_writes();

    // Each disk comes here, and one note per sleep is enough.
    if (hibernates && InterlockedExchange(&noted, 1) == 0)
        leave_sleep_note();
}

static NTSTATUS pass_power_irp(watcher_extension* ext, PIRP Irp) {
    PoStartNextPowerIrp(Irp);
    IoSkipCurrentIrpStackLocation(Irp);

    return PoCallDriver(ext->lower, Irp);
}

_Function_class_(IO_WORKITEM_ROUTINE)
static void __stdcall drain_and_pass(PDEVICE_OBJECT DeviceObject, PVOID con) {
    watcher_extension* ext = DeviceObject->DeviceExtension;

    UNUSED(con);

    stop_writes(ext->hibernates);
    pass_power_irp(ext, ext->sleep_irp);
}

static void wake_up(void) {
    KIRQL irql;
    bool start;

    KeAcquireSpinLock(&sleep_lock, &irql);
    start = asleep && !checking;
    check_again = asleep && checking;
    checking = checking || start;
    KeReleaseSpinLock(&sleep_lock, irql);

    if (start)
        IoQueueWorkItem(check_item, check_disks, CriticalWorkQueue, NULL);
}

_Function_class_(IO_COMPLETION_ROUTINE)
static NTSTATUS __stdcall usage_completion(PDEVICE_OBJECT DeviceObject, PIRP Irp, PVOID con) {
    PDEVICE_OBJECT lower = con;

    // The disk below can't be paged out any more once it holds a page file, so neither can we.
    if (lower->Flags & DO_POWER_PAGABLE)
        DeviceObject->Flags |= DO_POWER_PAGABLE;
    else
        DeviceObject->Flags &= ~DO_POWER_PAGABLE;

    if (Irp->PendingReturned)
        IoMarkIrpPending(Irp);

    return STATUS_CONTINUE_COMPLETION;
}

static NTSTATUS watcher_dispatch(PDEVICE_OBJECT DeviceObject, PIRP Irp) {
    watcher_extension* ext = DeviceObject->DeviceExtension;
    PIO_STACK_LOCATION IrpSp = IoGetCurrentIrpStackLocation(Irp);
    PDEVICE_OBJECT lower = ext->lower;
    UCHAR major = IrpSp->MajorFunction, minor = IrpSp->MinorFunction;
    NTSTATUS Status;

    if (major == IRP_MJ_POWER) {
        if (minor == IRP_MN_SET_POWER && IrpSp->Parameters.Power.Type == SystemPowerState) {
            SYSTEM_POWER_STATE state = IrpSp->Parameters.Power.State.SystemState;

            if (state == PowerSystemWorking)
                wake_up();
            else if (state < PowerSystemShutdown && check_item) {
                // In hybrid sleep, Windows also saves its session, for when the power fails.
                bool hibernates = state == PowerSystemHibernate ||
                                  IrpSp->Parameters.Power.SystemPowerStateContext.TargetSystemState == PowerSystemHibernate;

                if (KeGetCurrentIrql() == PASSIVE_LEVEL) {
                    stop_writes(hibernates);
                } else {
                    IoMarkIrpPending(Irp);
                    ext->sleep_irp = Irp;
                    ext->hibernates = hibernates;
                    IoQueueWorkItem(ext->drain_item, drain_and_pass, CriticalWorkQueue, NULL);
                    return STATUS_PENDING;
                }
            }
        }

        return pass_power_irp(ext, Irp);
    }

    if (major == IRP_MJ_PNP && minor == IRP_MN_DEVICE_USAGE_NOTIFICATION) {
        IoCopyCurrentIrpStackLocationToNext(Irp);
        IoSetCompletionRoutine(Irp, usage_completion, lower, true, true, true);
        return IoCallDriver(lower, Irp);
    }

    IoSkipCurrentIrpStackLocation(Irp);
    Status = IoCallDriver(lower, Irp);

    if (major == IRP_MJ_PNP && minor == IRP_MN_REMOVE_DEVICE) {
        IoDetachDevice(lower);
        IoFreeWorkItem(ext->drain_item);
        IoDeleteDevice(DeviceObject);
    }

    return Status;
}

// What a stale volume still does: let go of its files, and answer Windows about the volume itself.
static bool works_when_stale(PIO_STACK_LOCATION IrpSp) {
    switch (IrpSp->MajorFunction) {
        case IRP_MJ_READ:
            return IrpSp->MinorFunction & IRP_MN_COMPLETE; // gives memory back
        case IRP_MJ_FILE_SYSTEM_CONTROL:
            return IrpSp->MinorFunction == IRP_MN_VERIFY_VOLUME;
        case IRP_MJ_CREATE:
        case IRP_MJ_WRITE:
        case IRP_MJ_QUERY_INFORMATION:
        case IRP_MJ_SET_INFORMATION:
        case IRP_MJ_QUERY_EA:
        case IRP_MJ_DIRECTORY_CONTROL:
        case IRP_MJ_QUERY_VOLUME_INFORMATION:
        case IRP_MJ_QUERY_SECURITY:
            return false;
        default:
            return true;
    }
}

_Function_class_(DRIVER_DISPATCH)
static NTSTATUS __stdcall dispatch(PDEVICE_OBJECT DeviceObject, PIRP Irp) {
    uint32_t* type = DeviceObject->DeviceExtension;

    if (type && *type == VCB_TYPE_WATCHER)
        return watcher_dispatch(DeviceObject, Irp);

    if (type && *type == VCB_TYPE_DEAD_END) {
        Irp->IoStatus.Status = STATUS_VOLUME_DISMOUNTED;
        Irp->IoStatus.Information = 0;
        IoCompleteRequest(Irp, IO_NO_INCREMENT);
        return STATUS_VOLUME_DISMOUNTED;
    }

    if (type && *type == VCB_TYPE_FS && ((device_extension*)type)->stale && !works_when_stale(IoGetCurrentIrpStackLocation(Irp))) {
        Irp->IoStatus.Status = STATUS_VOLUME_DISMOUNTED;
        Irp->IoStatus.Information = 0;
        IoCompleteRequest(Irp, IO_NO_INCREMENT);
        return STATUS_VOLUME_DISMOUNTED;
    }

    return real_dispatch[IoGetCurrentIrpStackLocation(Irp)->MajorFunction](DeviceObject, Irp);
}

// Puts a small device on top of the partition's, to hear when its disk goes to sleep. Our own devices are
// no use for that: they are not in the stack of the disk, so Windows gives them no fixed order with it. The
// system-wide callback for sleep comes too early, as Windows still waits for writes after it.
void watch_sleep(PDEVICE_OBJECT devobj) {
    NTSTATUS Status;
    PDEVICE_OBJECT watcher, top = IoGetAttachedDeviceReference(devobj);
    watcher_extension* ext;
    bool found = false;

    KeWaitForSingleObject(&watcher_lock, Executive, KernelMode, false, NULL);

    while (top) {
        PDEVICE_OBJECT next = IoGetLowerDeviceObject(top);
        uint32_t* type = top->DeviceExtension;

        found = found || (top->DriverObject == drvobj && type && *type == VCB_TYPE_WATCHER);
        ObDereferenceObject(top);
        top = next;
    }

    if (found)
        goto end;

    Status = IoCreateDevice(drvobj, sizeof(watcher_extension), NULL, devobj->DeviceType, 0, false, &watcher);
    if (!NT_SUCCESS(Status)) {
        ERR("IoCreateDevice returned %08lx\n", Status);
        goto end;
    }

    ext = watcher->DeviceExtension;
    ext->type = VCB_TYPE_WATCHER;
    ext->drain_item = IoAllocateWorkItem(watcher);
    if (!ext->drain_item) {
        ERR("out of memory\n");
        IoDeleteDevice(watcher);
        goto end;
    }

    Status = IoAttachDeviceToDeviceStackSafe(watcher, devobj, &ext->lower);
    if (!NT_SUCCESS(Status)) {
        ERR("IoAttachDeviceToDeviceStackSafe returned %08lx\n", Status);
        IoFreeWorkItem(ext->drain_item);
        IoDeleteDevice(watcher);
        goto end;
    }

    watcher->Characteristics |= ext->lower->Characteristics & (FILE_REMOVABLE_MEDIA | FILE_READ_ONLY_DEVICE | FILE_FLOPPY_DISKETTE);
    watcher->Flags |= ext->lower->Flags & (DO_BUFFERED_IO | DO_DIRECT_IO | DO_POWER_PAGABLE);
    watcher->Flags &= ~DO_DEVICE_INITIALIZING;

end:
    KeReleaseMutex(&watcher_lock, false);
}

// Comes after the driver has filled in its MajorFunction table.
void init_sleep(PDEVICE_OBJECT DeviceObject) {
    KeInitializeSpinLock(&sleep_lock);
    KeInitializeEvent(&awake, NotificationEvent, true);
    KeInitializeMutex(&watcher_lock, 0);
    KeInitializeMutex(&save_lock, 0);
    InitializeListHead(&mounting);

    if (NT_SUCCESS(IoCreateDevice(drvobj, sizeof(uint32_t), NULL, FILE_DEVICE_DISK, 0, false, &dead_end))) {
        *(uint32_t*)dead_end->DeviceExtension = VCB_TYPE_DEAD_END;
        dead_end->Flags &= ~DO_DEVICE_INITIALIZING;
    } else
        ERR("could not make the device for disks that changed during sleep\n");

    check_item = IoAllocateWorkItem(DeviceObject);
    if (!check_item)
        ERR("out of memory\n");

    for (unsigned int i = 0; i <= IRP_MJ_MAXIMUM_FUNCTION; i++) {
        real_dispatch[i] = drvobj->MajorFunction[i];
        drvobj->MajorFunction[i] = dispatch;
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
