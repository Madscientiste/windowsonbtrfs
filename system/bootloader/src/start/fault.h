#pragma once
#include <stdint.h>
#include <string_view>
#include "quibble.h"
#include "x86.h"

// What our own start of Windows does now. It shows in the top right corner, and in the message about a fault.
void boot_step(std::string_view what);
const char* current_step();
// From here on, a processor fault prints where it happened and the current step.
void catch_faults();
void release_faults();
// Sets our handlers in a table of 256 entries.
void fault_entries(idt_entry* table, uint16_t selector);
// The table that the processor uses now, with our handlers.
void copy_faults(idt_entry* table);
