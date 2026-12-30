#pragma once

// An older boot loader beside ours, for when the newest one can't start Windows. docs/boot-log.md says when the menu
// offers it. Nothing but a person's choice starts it.
bool spare_exists();
void choose_spare();
// Only returns when nobody chose it.
void start_chosen_spare();
