#pragma once
#include <string_view>
#include "quibble.h"

// The diary of each start, on the boot partition. docs/boot-log.md has its format. Every function does nothing when
// there is no log, or when it was closed: a start never waits for its log, and never fails because of it.

// Finds the log, or makes it. It writes nothing about this start yet.
void bootlog_open();
// One sentence for the menu when the last start never got to its hand-over, or an empty text.
const char* bootlog_trouble();
// Writes what the loader does next, with all facts since the last step.
void bootlog_step(std::string_view what);
// The same for a long step without disk access. If it takes over 3 seconds, the log also gets boot_step's last text.
void bootlog_long_step(std::string_view what);
// Kept in memory until the next step.
void bootlog_fact(const char* name, std::string_view value);
// The choice in the menu and its options, without anything a person typed.
void bootlog_choice(const char* options);
// Writes an error at once, because the loader may wait for a key after it.
void bootlog_error(const char* what, EFI_STATUS Status);
// The last step. It closes the log. Only a new step opens it again.
void bootlog_end(std::string_view what, std::string_view more = "");
