/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */

#include "spare.h"
#include "bootlog.h"
#include "misc.h"
#include "menu/print.h"

static const wchar_t spare_path[] = L"\\EFI\\WindowsOnBtrfs\\loader-old.efi";
static bool chosen;

static EFI_HANDLE own_partition() {
    EFI_GUID guid = EFI_LOADED_IMAGE_PROTOCOL_GUID;
    EFI_LOADED_IMAGE_PROTOCOL* image;

    return EFI_ERROR(systable->BootServices->HandleProtocol(image_handle, &guid, (void**)&image)) ? nullptr : image->DeviceHandle;
}

bool spare_exists() {
    EFI_GUID guid = SIMPLE_FILE_SYSTEM_PROTOCOL;
    EFI_HANDLE partition = own_partition();
    EFI_FILE_IO_INTERFACE* fs;
    EFI_FILE_HANDLE root, file;

    if (!partition || EFI_ERROR(systable->BootServices->HandleProtocol(partition, &guid, (void**)&fs)) ||
        EFI_ERROR(fs->OpenVolume(fs, &root)))
        return false;

    EFI_STATUS Status = root->Open(root, &file, (CHAR16*)spare_path, EFI_FILE_MODE_READ, 0);

    root->Close(root);
    if (!EFI_ERROR(Status))
        file->Close(file);
    return !EFI_ERROR(Status);
}

void choose_spare() {
    chosen = true;
    bootlog_end("starting the older boot loader");
}

void start_chosen_spare(EFI_STATUS services) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_GUID guid = EFI_DEVICE_PATH_PROTOCOL_GUID;
    EFI_DEVICE_PATH *partition, *path;
    EFI_HANDLE image;
    UINTN event;

    if (!chosen)
        return;

    EFI_STATUS Status = services;

    if (!EFI_ERROR(Status))
        Status = bs->HandleProtocol(own_partition(), &guid, (void**)&partition);
    if (!EFI_ERROR(Status))
        Status = create_file_device_path(bs, partition, spare_path, &path);
    // The firmware checks the signature here when Secure Boot is on.
    if (!EFI_ERROR(Status))
        Status = bs->LoadImage(false, image_handle, path, nullptr, 0, &image);
    if (!EFI_ERROR(Status))
        Status = bs->StartImage(image, nullptr, nullptr);

    bootlog_step("the older boot loader did not start Windows");
    print_string("The older boot loader did not start Windows. Press a key to restart the computer.\n");
    print_error("loader-old.efi", Status);
    bs->WaitForEvent(1, &systable->ConIn->WaitForKey, &event);
    systable->RuntimeServices->ResetSystem(EfiResetCold, EFI_SUCCESS, 0, nullptr);
}
