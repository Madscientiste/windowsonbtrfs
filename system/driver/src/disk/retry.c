// A disk that is busy, resets itself or loses its link for a moment refuses writes. They are sent again until it is back.
// SPDX-License-Identifier: LGPL-3.0-or-later

#include "../btrfs_drv.h"

// A disk may need this long to come back, and everything that saves waits in the meantime.
#define PATIENCE 600000000 // 60 seconds, in units of 100 ns
#define FIRST_WAIT_MS 100
#define LONGEST_WAIT_MS 1000

_Function_class_(IO_COMPLETION_ROUTINE)
static NTSTATUS __stdcall retry_completion(PDEVICE_OBJECT DeviceObject, PIRP Irp, PVOID conptr) {
    UNUSED(DeviceObject);
    UNUSED(Irp);

    KeSetEvent(conptr, 0, false);

    return STATUS_MORE_PROCESSING_REQUIRED;
}

static NTSTATUS send(device* dev, PMDL mdl, void* buf, uint64_t offset, uint32_t length, bool first_superblock) {
    PDEVICE_OBJECT devobj = dev->devobj; // becomes NULL when somebody unplugs the disk
    NTSTATUS Status;
    KEVENT done;
    PIRP Irp;
    PIO_STACK_LOCATION IrpSp;
    void* superblock = buf;

    if (!devobj)
        return STATUS_DEVICE_NOT_CONNECTED;

    if (!(devobj->Flags & DO_DIRECT_IO) && mdl) {
        buf = MmGetSystemAddressForMdlSafe(mdl, HighPagePriority);
        if (!buf)
            return STATUS_INSUFFICIENT_RESOURCES;
    }

    Irp = IoAllocateIrp(devobj->StackSize, false);
    if (!Irp)
        return STATUS_INSUFFICIENT_RESOURCES;

    IrpSp = IoGetNextIrpStackLocation(Irp);
    IrpSp->MajorFunction = IRP_MJ_WRITE;
    IrpSp->FileObject = dev->fileobj;
    IrpSp->Flags = first_superblock ? SL_WRITE_THROUGH : 0;
    IrpSp->Parameters.Write.Length = length;
    IrpSp->Parameters.Write.ByteOffset.QuadPart = offset;

    if (devobj->Flags & DO_BUFFERED_IO) {
        Irp->AssociatedIrp.SystemBuffer = buf;
        Irp->Flags = IRP_BUFFERED_IO;
    } else if (devobj->Flags & DO_DIRECT_IO)
        Irp->MdlAddress = mdl;
    else
        Irp->UserBuffer = buf;

    KeInitializeEvent(&done, NotificationEvent, false);
    IoSetCompletionRoutine(Irp, retry_completion, &done, true, true, true);

    begin_disk_write();
    IoCallDriver(disk_for_write(dev, devobj), Irp);
    KeWaitForSingleObject(&done, Executive, KernelMode, false, NULL);
    Status = Irp->IoStatus.Status;

    // the check after a sleep compares these, so they change together
    if (first_superblock && NT_SUCCESS(Status))
        RtlCopyMemory(dev->written_csum, superblock, sizeof(dev->written_csum));

    end_disk_write();

    IoFreeIrp(Irp);

    return Status;
}

// Waiting does not help with these.
static bool is_final(NTSTATUS Status) {
    return is_gone(Status) || Status == STATUS_MEDIA_WRITE_PROTECTED || Status == STATUS_INVALID_PARAMETER ||
           Status == STATUS_INVALID_DEVICE_REQUEST || Status == STATUS_VERIFY_REQUIRED || Status == STATUS_WRONG_VOLUME ||
           Status == STATUS_VOLUME_DISMOUNTED; // from dead_end in sleep.c
}

// Sends one failed write again. buf is only needed without an MDL, and for the first superblock.
// Each write gets a minute, also when the others work, or one bad sector would block every save for ever.
// On a dead disk all writes share that minute, so it does not cost a minute for each of them.
NTSTATUS retry_write(device_extension* Vcb, device* dev, PMDL mdl, void* buf, uint64_t offset, uint32_t length,
                     bool first_superblock, NTSTATUS Status) {
    LONG wait = FIRST_WAIT_MS;
    LONGLONG start = KeQueryUnbiasedInterruptTime();

    InterlockedCompareExchange64(&Vcb->writes_fail_since, start, 0);

    WARN("a write failed with %08lx, trying again\n", Status);
    if (Status != STATUS_CANCELLED) // our own doing, after an error in another copy
        log_device_error(Vcb, dev, BTRFS_DEV_STAT_WRITE_ERRS);

    while (!is_final(Status)) {
        LARGE_INTEGER delay;
        LONGLONG since = InterlockedCompareExchange64(&Vcb->writes_fail_since, 0, 0);
        LONGLONG now = KeQueryUnbiasedInterruptTime();

        // since is 0 when another write has just reached the disk
        if (now - start > PATIENCE || (since && now - since > PATIENCE))
            break;

        delay.QuadPart = (LONGLONG)wait * -10000;
        KeDelayExecutionThread(KernelMode, false, &delay);
        wait = min(wait * 2, LONGEST_WAIT_MS);

        Status = send(dev, mdl, buf, offset, length, first_superblock);
        if (NT_SUCCESS(Status)) {
            writes_work(Vcb);
            return Status;
        }

        InterlockedCompareExchange64(&Vcb->writes_fail_since, KeQueryUnbiasedInterruptTime(), 0);
    }

    ERR("a write failed for good with %08lx\n", Status);

    return Status;
}

void writes_work(device_extension* Vcb) {
    if (Vcb->writes_fail_since)
        InterlockedExchange64(&Vcb->writes_fail_since, 0);
}
