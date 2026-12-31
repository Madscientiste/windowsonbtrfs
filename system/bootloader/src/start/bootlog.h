#pragma once
#include <string_view>
#include "quibble.h"

// The diary of each start (docs/boot-log.md). Without a log, or once it is closed, every function does nothing.

// Finds the log, or makes it. It writes nothing about this start yet.
void bootlog_open();
// One sentence for the menu when the last start never got to its hand-over, or an empty text.
const char* bootlog_trouble();
// Whether that was a normal start. A snapshot can be broken itself, and says nothing about the boot loader.
bool bootlog_blames_loader();
// Puts the snapshot's name in that sentence.
void bootlog_name_snapshot(const boot_option* options, unsigned int num);
// Writes what the loader does next, with all facts since the last step.
void bootlog_step(std::string_view what);
// The same for a long step without disk access. If it takes over 3 seconds, the log also gets boot_step's last text.
void bootlog_long_step(std::string_view what);
// Kept in memory until the next step.
void bootlog_fact(const char* name, std::string_view value);
// The choice in the menu and its options, without anything a person typed.
void bootlog_choice(const char* options);
// Written at once, because the loader may wait for a key after it.
void bootlog_error(const char* what, EFI_STATUS Status);
// The last step. It closes the log. Only a new step opens it again.
void bootlog_end(std::string_view what, std::string_view more = "");
