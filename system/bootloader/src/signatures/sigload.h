// The firmware side of the signature check: is Secure Boot on, where the catalogs are, what the screen says.
#pragma once

#include <efibind.h>
#include <efidef.h>
#include <efidevp.h>
#include <efiprot.h>
#include <eficon.h>
#include <efiapi.h>
#include <stddef.h>
#include <stdint.h>

bool sig_secure_boot();

// Whether the firmware knows Secure Boot at all, also when it is off.
bool sig_has_secure_boot();

// A line for the tests, on the serial port.
void sig_serial(const char* line);

// With Secure Boot on, blanks the options that would let unsigned code into Windows.
void sig_filter_options(char* options);

// Turns the check on when Secure Boot is on, or when forced. The folder must stay open until sig_report.
void sig_start(EFI_FILE_HANDLE system32, bool forced);

// The name to show for the next program.
void sig_name(const wchar_t* name);

// EFI_SECURITY_VIOLATION when the check is on and the program has no good signature.
EFI_STATUS sig_check_file(const uint8_t* data, size_t size);

// Says how many programs were checked and how long it took, and frees the catalogs.
void sig_report();

// SPDX-License-Identifier: LGPL-3.0-or-later
