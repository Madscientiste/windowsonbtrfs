#pragma once

#include <efi.h>

// An older boot loader beside ours, for when the newest one can't start Windows. docs/boot-log.md says when the menu
// offers it. Nothing but a person's choice starts it.
bool spare_exists();
// Before choose_spare. If it returns false, a hibernated Windows is still there that must not wake.
bool prepare_spare();
void choose_spare();
// Only returns when nobody chose it. services: whether the firmware gave our services back. The older loader would use
// ours instead of its own.
void start_chosen_spare(EFI_STATUS services);
