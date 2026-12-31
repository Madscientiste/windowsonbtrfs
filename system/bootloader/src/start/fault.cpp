/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */

#include <string.h>
#include <wchar.h>
#include <intrin.h>
#include "bootlog.h"
#include "fault.h"
#include "misc.h"
#include "quibble.h"
#include "win.h"
#include "menu/print.h"

extern "C" uint8_t __ImageBase[];

typedef struct {
    uint64_t vector, error, rip;
} fault_frame;

static idt_entry table[NUM_IDT] __attribute__((aligned(16)));
static GDTIDT firmware_table;
static char step[160];

// The processor pushes an error code for some faults only. The others get a 0, so that the frames are the same.
#define FAULT(n, code) asm("loader_fault_" #n ":\n" code "push $" #n "\njmp loader_fault_common\n"); \
    extern "C" void loader_fault_##n();
FAULT(0, "push $0\n")
FAULT(6, "push $0\n")
FAULT(12, "")
FAULT(13, "")
FAULT(14, "")
FAULT(18, "push $0\n")
asm("loader_fault_common:\n"
    "mov %rsp, %rcx\n"
    "cld\n"
    "and $-16, %rsp\n"
    "sub $32, %rsp\n"
    "call loader_fault\n");

static const struct {
    uint8_t vector;
    void (*handler)();
    const char* name;
} faults[] = {
    {0, loader_fault_0, "division by zero"},   {6, loader_fault_6, "bad instruction"},
    {12, loader_fault_12, "stack fault"},      {13, loader_fault_13, "protection fault"},
    {14, loader_fault_14, "page fault"},       {18, loader_fault_18, "machine check"},
};

// The first serial port, without the firmware: it may be gone by now. A computer without that port answers 0xff.
static void serial(const char* s) {
    for (; *s; s++) {
        for (unsigned int i = 0; i < 100000 && !(__inbyte(0x3fd) & 0x20); i++) {
        }
        __outbyte(0x3f8, *s);
    }
}

[[noreturn]] static void stop(const char* what, uintptr_t where, const uint64_t* address) {
    static bool stopping;
    static char s[400];
    char *p, *reason;

    // Drawing the message can fail too. Then this runs again, and only the serial port gets it.
    if (!stopping) {
        stopping = true;
        p = reason = stpcpy(s, "\nThe boot loader stopped: ");
        p = stpcpy(p, what);
        // The place inside quibble.efi, so that it does not depend on where the firmware put it.
        p = stpcpy(p, " at loader+");
        p = hex_to_str(p, where - (uintptr_t)__ImageBase);
        if (address) {
            p = stpcpy(p, ", address ");
            p = hex_to_str(p, *address);
        }
        p = stpcpy(p, ".\nIt was busy with: ");
        p = stpcpy(p, step);
        p = stpcpy(p, ".\n");
        print_string(s);
        bootlog_end("stopped: ", reason);
    }
    serial(s); // last: a port that never gets ready makes each letter wait
    while (true) {
        halt();
    }
}

extern "C" [[noreturn]] __attribute__((used)) void loader_fault(const fault_frame* f) {
    uint64_t address = __readcr2();
    const char* name = "fault";

    for (const auto& fault : faults) {
        if (fault.vector == f->vector)
            name = fault.name;
    }
    stop(name, f->rip, f->vector == 14 ? &address : nullptr);
}

// The libraries call this when they give up.
extern "C" void abort() {
    stop("a library gave up", (uintptr_t)__builtin_return_address(0), nullptr);
}

void boot_step(std::string_view what) {
    size_t size = what.size() < sizeof(step) ? what.size() : sizeof(step) - 1;

    memcpy(step, what.data(), size);
    step[size] = 0;
    print_corner(step);
}

const char* current_step() {
    return step;
}

void fault_entries(idt_entry* idt, uint16_t selector) {
    for (const auto& fault : faults) {
        auto handler = (uintptr_t)fault.handler;

        idt[fault.vector] = {(uint16_t)handler, selector, 0, 0x8e, (uint16_t)(handler >> 16), (uint32_t)(handler >> 32), 0};
    }
}

void copy_faults(idt_entry* idt) {
    GDTIDT now;
    uint16_t cs;

    asm volatile("sidt %0" : "=m"(now));
    asm volatile("mov %%cs, %0" : "=r"(cs));
    memset(idt, 0, sizeof(table));
    memcpy(idt, (void*)now.Base, now.Limit + 1u < sizeof(table) ? now.Limit + 1u : sizeof(table));
    fault_entries(idt, cs);
}

void catch_faults() {
    GDTIDT ours = {sizeof(table) - 1, (uintptr_t)table};

    asm volatile("sidt %0" : "=m"(firmware_table));
    copy_faults(table); // the firmware's timer keeps its entry
    asm volatile("lidt %0" : : "m"(ours));
}

void release_faults() {
    asm volatile("lidt %0" : : "m"(firmware_table));
}
