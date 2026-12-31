/* Copyright (c) Mark Harmstone 2020
 *
 * This file is part of btrfs-efi.
 *
 * btrfs-efi is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Lesser General Public Licence as published by
 * the Free Software Foundation, either version 3 of the Licence, or
 * (at your option) any later version.
 *
 * btrfs-efi is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Lesser General Public Licence for more details.
 *
 * You should have received a copy of the GNU Lesser General Public Licence
 * along with btrfs-efi.  If not, see <http://www.gnu.org/licenses/>. */

#pragma once

#define EFI_QUIBBLE_PROTOCOL_GUID { 0x98BCC8FF, 0xD212, 0x4B09, {0x84, 0x0C, 0x43, 0x19, 0xAD, 0x2E, 0xD3, 0x6A } }

typedef struct _EFI_QUIBBLE_PROTOCOL EFI_QUIBBLE_PROTOCOL;

typedef EFI_STATUS (EFIAPI* EFI_QUIBBLE_GET_ARC_NAME) (
    IN EFI_QUIBBLE_PROTOCOL* This,
    OUT char* ArcName,
    IN OUT UINTN* ArcNameLen
);

typedef EFI_STATUS (EFIAPI* EFI_QUIBBLE_GET_WINDOWS_DRIVER_NAME) (
    IN EFI_QUIBBLE_PROTOCOL* This,
    OUT CHAR16* DriverName,
    IN OUT UINTN* DriverNameLen
);

typedef struct _EFI_QUIBBLE_PROTOCOL {
    EFI_QUIBBLE_GET_ARC_NAME GetArcName;
    EFI_QUIBBLE_GET_WINDOWS_DRIVER_NAME GetWindowsDriverName;
} EFI_QUIBBLE_PROTOCOL;

#define EFI_OPEN_SUBVOL_GUID { 0x5861E4D5, 0xC7F1, 0x4932, {0xA0, 0x81, 0xF2, 0x2A, 0xAE, 0x8A, 0x82, 0x98 } }

typedef struct _EFI_OPEN_SUBVOL_PROTOCOL EFI_OPEN_SUBVOL_PROTOCOL;

typedef EFI_STATUS (EFIAPI* EFI_OPEN_SUBVOL_FUNC) (
    IN EFI_OPEN_SUBVOL_PROTOCOL* This,
    IN UINT64 Subvol,
    OUT EFI_FILE_HANDLE* File
);

/* Not part of upstream Quibble: OpenVolume then shows this subvolume as the whole disk. 0 is the default one. */
typedef EFI_STATUS (EFIAPI* EFI_SHOW_SUBVOL_FUNC) (
    IN EFI_OPEN_SUBVOL_PROTOCOL* This,
    IN UINT64 Subvol
);

typedef struct _EFI_OPEN_SUBVOL_PROTOCOL {
    EFI_OPEN_SUBVOL_FUNC OpenSubvol;
    EFI_SHOW_SUBVOL_FUNC ShowSubvol;
} EFI_OPEN_SUBVOL_PROTOCOL;

/* Not part of upstream Quibble: lists the subvolumes, so the menu can offer the snapshots. */
#define EFI_LIST_SUBVOLS_GUID { 0x3d1f0c52, 0x7a0e, 0x4b7c, {0x9b, 0x36, 0x52, 0x1e, 0x0b, 0xd4, 0x6c, 0x11 } }

typedef enum {
    SUBVOL_OURS,
    SUBVOL_OF_A_USER, // someone who is no administrator made it
    SUBVOL_OWNER_UNKNOWN // reading it failed
} EFI_SUBVOL_OWNER;

typedef struct {
    UINT64 id;
    UINT64 created; // seconds since 1970, UTC
    BOOLEAN readonly;
    BOOLEAN is_default;
    EFI_SUBVOL_OWNER owner;
    char name[256];
} EFI_SUBVOL_INFO;

typedef struct _EFI_LIST_SUBVOLS_PROTOCOL EFI_LIST_SUBVOLS_PROTOCOL;

typedef EFI_STATUS (EFIAPI* EFI_LIST_SUBVOLS_FUNC) (
    IN EFI_LIST_SUBVOLS_PROTOCOL* This,
    IN OUT UINTN* Count,
    OUT EFI_SUBVOL_INFO* Subvols
);

typedef struct _EFI_LIST_SUBVOLS_PROTOCOL {
    EFI_LIST_SUBVOLS_FUNC ListSubvols;
} EFI_LIST_SUBVOLS_PROTOCOL;

#define EFI_QUIBBLE_INFO_PROTOCOL_GUID { 0x89498E00, 0xAE8F, 0x4B23, {0x86, 0x11, 0x71, 0x2A, 0xE1, 0x2F, 0xC8, 0xD9 } }

typedef void (EFIAPI* EFI_QUIBBLE_INFO_PRINT) (
    IN const char* s
);

typedef struct _EFI_QUIBBLE_INFO_PROTOCOL {
    EFI_QUIBBLE_INFO_PRINT Print;
} EFI_QUIBBLE_INFO_PROTOCOL;

/* Not part of upstream Quibble: calls back when anybody opens a file with this name. */
#define EFI_WATCH_FILE_GUID { 0x6e0b1a3c, 0x41d7, 0x4f0e, {0xa2, 0x58, 0x0c, 0x93, 0x7d, 0x1b, 0x64, 0xe5 } }

typedef struct _EFI_WATCH_FILE_PROTOCOL EFI_WATCH_FILE_PROTOCOL;

typedef void (EFIAPI* EFI_WATCH_FILE_CALLBACK) (void);

typedef EFI_STATUS (EFIAPI* EFI_WATCH_FILE_FUNC) (
    IN EFI_WATCH_FILE_PROTOCOL* This,
    IN const CHAR16* Name,
    IN EFI_WATCH_FILE_CALLBACK Callback
);

typedef struct _EFI_WATCH_FILE_PROTOCOL {
    EFI_WATCH_FILE_FUNC WatchFile;
} EFI_WATCH_FILE_PROTOCOL;
