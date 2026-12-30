// For test builds with DEFINE=LOG_REFUSALS: shows what Windows asks for and does not get.

#include "btrfs_drv.h"

#include <stdio.h>

PCHAR NTAPI PsGetProcessImageFileName(PEPROCESS Process);

// Writes each kind of request the driver refuses to the serial port, once per program.
void log_refusal(PIRP Irp) {
    static LONG seen[4096];
    PIO_STACK_LOCATION sp = IoGetCurrentIrpStackLocation(Irp);
    NTSTATUS Status = Irp->IoStatus.Status;
    ULONG code = 0;
    char text[160];
    const char* name;
    uint32_t hash;

    switch (Status) {
        case STATUS_INVALID_DEVICE_REQUEST:
        case STATUS_NOT_IMPLEMENTED:
        case STATUS_NOT_SUPPORTED:
        case STATUS_INVALID_PARAMETER:
        case STATUS_INVALID_INFO_CLASS:
        case STATUS_EAS_NOT_SUPPORTED:
        case STATUS_UNSUCCESSFUL:
        case STATUS_INTERNAL_ERROR:
        case STATUS_PURGE_FAILED:
            break;
        default:
            return;
    }

    switch (sp->MajorFunction) {
        case IRP_MJ_FILE_SYSTEM_CONTROL: code = sp->Parameters.FileSystemControl.FsControlCode; break;
        case IRP_MJ_DEVICE_CONTROL: code = sp->Parameters.DeviceIoControl.IoControlCode; break;
        case IRP_MJ_QUERY_VOLUME_INFORMATION: code = sp->Parameters.QueryVolume.FsInformationClass; break;
        case IRP_MJ_QUERY_INFORMATION: code = sp->Parameters.QueryFile.FileInformationClass; break;
        case IRP_MJ_SET_INFORMATION: code = sp->Parameters.SetFile.FileInformationClass; break;
        case IRP_MJ_DIRECTORY_CONTROL: code = sp->Parameters.QueryDirectory.FileInformationClass; break;
        case IRP_MJ_CREATE: code = sp->Parameters.Create.Options; break;
    }

    name = PsGetProcessImageFileName(IoGetCurrentProcess());
    hash = (uint32_t)Status * 31 + code * 131 + sp->MajorFunction * 7 + sp->MinorFunction;
    for (const char* c = name; *c; c++) hash = hash * 33 + *c;
    hash |= 1;

    for (unsigned int i = 0; i < 4096; i++) {
        LONG old = InterlockedCompareExchange(&seen[(hash + i) % 4096], (LONG)hash, 0);

        if (old == (LONG)hash) return;
        if (old == 0) break;
    }

    _snprintf(text, sizeof(text) - 1, "\r\nREFUSED %s %x major %u minor %u code %x status %x\r\n", name, (unsigned int)(ULONG_PTR)PsGetCurrentProcessId(),
              sp->MajorFunction, sp->MinorFunction, (unsigned int)code, (unsigned int)Status);
    text[sizeof(text) - 1] = 0;

    for (const char* c = text; *c; c++) {
        for (unsigned int i = 0; i < 10000 && !(__inbyte(0x3fd) & 0x20); i++) { }
        __outbyte(0x3f8, *c);
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
