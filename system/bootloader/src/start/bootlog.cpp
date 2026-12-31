/* This file is part of the Windows on btrfs boot loader, and free software under the GNU Lesser General Public
 * Licence, version 3 or later. See LICENCE. */

#include <string.h>
#include <intrin.h>
#include <utility>
#include "bootlog.h"
#include "config.h"
#include "fault.h"
#include "misc.h"
#include "x86.h"
#include "signatures/sigload.h"

static constexpr size_t BLOCK = 2048, BLOCKS = 64, SECTOR = 512, ROOM_FOR_END = 400;
static constexpr uint64_t LAST_NUMBER = 999999999; // the format has no more digits
static constexpr uint64_t MOST_MS = 200;          // after this, only the last step is written
static constexpr uint64_t FREE_SPACE = 2 << 20;   // what a new log leaves on the partition, at least
static constexpr uint64_t WATCH = 3 * 10000000;   // 3 seconds, in units of 100 ns

static char block[BLOCK];
static size_t used;
static uint64_t number;          // of this start. 0: there is no log
static bool begun, busy, paused; // paused: no more steps, except the last one
static EFI_FILE_HANDLE file;
static EFI_EVENT watch;
static uint64_t began, ticks_per_ms, spent;
static unsigned int writes, errors;
static char trouble[255];        // print_string takes no more
static uint64_t failed_snapshot; // its number, when the last start was one that stopped

static bool put_at(uint64_t pos, const void* data, size_t size) {
    UINTN done = size;

    return !EFI_ERROR(file->SetPosition(file, pos)) && !EFI_ERROR(file->Write(file, &done, (void*)data)) && done == size;
}

// The folder of our installer, or the one of this loader on a computer without it.
static EFI_FILE_HANDLE open_dir() {
    EFI_GUID image_guid = EFI_LOADED_IMAGE_PROTOCOL_GUID, fs_guid = SIMPLE_FILE_SYSTEM_PROTOCOL;
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_LOADED_IMAGE_PROTOCOL* image;
    EFI_FILE_IO_INTERFACE* fs;
    EFI_FILE_HANDLE root, dir;

    if (EFI_ERROR(bs->HandleProtocol(image_handle, &image_guid, (void**)&image)) || !image->DeviceHandle ||
        EFI_ERROR(bs->HandleProtocol(image->DeviceHandle, &fs_guid, (void**)&fs)) ||
        EFI_ERROR(fs->OpenVolume(fs, &root)))
        return nullptr;

    EFI_STATUS Status = root->Open(root, &dir, (CHAR16*)L"EFI\\WindowsOnBtrfs", EFI_FILE_MODE_READ, 0);

    root->Close(root);
    if (EFI_ERROR(Status))
        Status = open_parent_dir(fs, image->FilePath, &dir);
    return EFI_ERROR(Status) ? nullptr : dir;
}

static EFI_STATUS open_log(EFI_FILE_HANDLE dir, uint64_t mode) {
    EFI_STATUS Status = dir->Open(dir, &file, (CHAR16*)L"boot.log", EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE | mode, 0);

    if (EFI_ERROR(Status))
        file = nullptr;
    return Status;
}

static bool has_room(EFI_FILE_HANDLE dir) {
    EFI_GUID guid = EFI_FILE_SYSTEM_INFO_ID;
    alignas(8) uint8_t buf[512];
    UINTN size = sizeof(buf);
    auto info = (EFI_FILE_SYSTEM_INFO*)buf;

    return !EFI_ERROR(dir->GetInfo(dir, &guid, &size, buf)) && !info->ReadOnly &&
           info->FreeSpace >= (BLOCK * BLOCKS) + FREE_SPACE;
}

static uint64_t file_size() {
    EFI_GUID guid = EFI_FILE_INFO_ID;
    alignas(8) uint8_t buf[1024];
    UINTN size = sizeof(buf);

    return EFI_ERROR(file->GetInfo(file, &guid, &size, buf)) ? 0 : ((EFI_FILE_INFO*)buf)->FileSize;
}

static void make_blank(char* all) {
    memset(all, ' ', BLOCK * BLOCKS);
    for (size_t i = 1; i <= BLOCKS; i++)
        all[(i * BLOCK) - 1] = '\n';
}

// Makes the file with its final size, so that no later start changes the partition's list of used space.
static bool make_file(EFI_FILE_HANDLE dir, char* all) {
    EFI_FILE_HANDLE other;

    if (!has_room(dir) || EFI_ERROR(open_log(dir, EFI_FILE_MODE_CREATE)))
        return false;
    make_blank(all);
    if (put_at(0, all, BLOCK * BLOCKS)) {
        // Closing any file makes the firmware save the list of used space. The file's entry must come after it:
        // after a power cut, space may be lost, but never used twice.
        if (!EFI_ERROR(dir->Open(dir, &other, (CHAR16*)L"\\", EFI_FILE_MODE_READ, 0)))
            other->Close(other);
        if (!EFI_ERROR(file->Flush(file)))
            return true;
    }
    file->Delete(file); // this closes it too
    file = nullptr;
    return false;
}

// The number in the first line of a block, or 0 when it is not a block of ours.
static uint64_t block_number(const char* s, size_t place) {
    static const char start[] = "=== start ", end[] = " ===\n";
    uint64_t n = 0;

    if (memcmp(s, start, sizeof(start) - 1))
        return 0;
    s += sizeof(start) - 1;
    for (int digits = 0; *s >= '0' && *s <= '9'; s++) {
        if (++digits > 9)
            return 0;
        n = (n * 10) + *s - '0';
    }
    return !memcmp(s, end, sizeof(end) - 1) && n % BLOCKS == place ? n : 0;
}

// The text of the last step in a block, or an empty one.
static std::string_view last_step(const char* s) {
    std::string_view last;

    for (const char *end, *stop = s + BLOCK; s < stop; s = end + 1) {
        for (end = s; end < stop && *end != '\n'; end++) {
        }

        std::string_view line(s, end - s);
        size_t at = line.find(" s  ");

        if (line.starts_with(" ") && at != line.npos && line[at - 1] >= '0' && line[at - 1] <= '9')
            last = { line.data() + at + 4, line.size() - at - 4 };
    }
    return last;
}

// Whether a block says nothing about how well this loader starts Windows.
static bool says_nothing(const char* s, std::string_view last) {
    // Another version can work where this one fails.
    if (std::string_view(s, BLOCK).find("\nloader: " LOADER_VERSION "\n") == std::string_view::npos)
        return true;
    // In the menu, a person can turn the computer off. After a pause of the log, nobody knows what came.
    for (std::string_view end : { "waiting for a choice", "left the menu", "log pauses here", "starting the older boot loader",
                                  "the older boot loader did not start Windows" }) {
        if (last.starts_with(end))
            return true;
    }
    return last.empty();
}

static void look_back(const char* all, uint64_t newest) {
    static const char snapshot[] = "\nchoice: snapshot ";
    std::string_view last;
    unsigned int count = 0;
    char* p;

    for (uint64_t n = newest; n > 0 && newest - n < BLOCKS; n--) {
        const char* s = &all[(n % BLOCKS) * BLOCK];
        std::string_view end = last_step(s);

        if (block_number(s, n % BLOCKS) != n || says_nothing(s, end))
            continue;
        if (end == "handed over to Windows")
            break;

        std::string_view block(s, BLOCK);
        size_t at = block.find(snapshot);

        if (at != block.npos) {
            for (at += sizeof(snapshot) - 1; n == newest && s[at] >= '0' && s[at] <= '9'; at++)
                failed_snapshot = (failed_snapshot * 10) + s[at] - '0';
            continue;
        }
        if (count++ == 0)
            last = end;
    }
    if (count == 0) {
        if (failed_snapshot)
            stpcpy(trouble, "The last start was a snapshot. It stopped before Windows.");
        return;
    }
    failed_snapshot = 0;
    p = stpcpy(trouble, "The last ");
    if (count > 1)
        p = stpcpy(dec_to_str(p, count), " starts with this boot loader stopped before Windows, the last one ");
    else
        p = stpcpy(p, "start with this boot loader stopped before Windows ");
    if (last.starts_with("stopped: ")) {
        p = stpcpy(p, "with this message: ");
        last.remove_prefix(9);
    } else
        p = stpcpy(p, "at this step: ");
    if (last.starts_with("still busy with: "))
        last.remove_prefix(17);
    while (last.size() > 140 || last.ends_with(".") || last.ends_with(" "))
        last.remove_suffix(1);
    memcpy(p, last.data(), last.size());
    stpcpy(p + last.size(), ".");
}

const char* bootlog_trouble() {
    return trouble;
}

bool bootlog_blames_loader() {
    return trouble[0] && !failed_snapshot;
}

void bootlog_name_snapshot(const boot_option* options, unsigned int num) {
    for (unsigned int i = 0; failed_snapshot && i < num; i++) {
        if (options[i].snapshot && options[i].subvol == failed_snapshot)
            stpcpy(stpcpy(stpcpy(trouble, "The snapshot \""), options[i].name), "\" stopped before Windows. Your normal Windows is not changed.");
    }
}

static void add(std::string_view s) {
    for (char c : s) {
        if (used < BLOCK - 1)
            block[used++] = c == '\n' || (c >= ' ' && c <= '~') ? c : '?';
    }
}

static void add_number(uint64_t n, unsigned int digits) {
    char s[24], *end = dec_to_str(s, n);

    for (size_t len = end - s; len < digits; len++)
        add("0");
    add({ s, (size_t)(end - s) });
}

static void add_step(std::string_view what, std::string_view more) {
    uint64_t hundredths = (__rdtsc() - began) / (ticks_per_ms * 10);

    for (uint64_t n = 1000; n > 1 && hundredths / 100 < n; n /= 10)
        add(" ");
    add_number(hundredths / 100, 1);
    add(".");
    add_number(hundredths % 100, 2);
    add(" s  ");
    add(what);
    add(more);
    add("\n");
}

static void add_time() {
    EFI_TIME now;

    if (EFI_ERROR(systable->RuntimeServices->GetTime(&now, nullptr)))
        return;
    add("time: ");
    add_number(now.Year, 4);
    for (auto [mark, n] : { std::pair{ "-", now.Month }, { "-", now.Day }, { " ", now.Hour }, { ":", now.Minute }, { ":", now.Second } }) {
        add(mark);
        add_number(n, 2);
    }
    add("\n");
}

// Writes the whole block over itself. What was there stays the same, so a power cut can only harm the new lines.
static void save() {
    uint64_t pos = (number % BLOCKS) * BLOCK, before = __rdtsc();
    bool good;

    if (!file) // the timer's own write can fail between a check and this one
        return;
    busy = true;
    memset(&block[used], ' ', BLOCK - used);
    block[BLOCK - 1] = '\n';
    // The first line comes last: until then, this is still the block of the oldest start.
    good = begun || (put_at(pos + SECTOR, &block[SECTOR], BLOCK - SECTOR) && !EFI_ERROR(file->Flush(file)));
    good = good && put_at(pos, block, BLOCK) && !EFI_ERROR(file->Flush(file));
    begun = true;
    busy = false;
    writes++;
    spent += __rdtsc() - before;
    if (!good) {
        file->Close(file);
        file = nullptr;
        number = 0;
    }
}

static void stop_watch() {
    if (watch)
        systable->BootServices->CloseEvent(watch);
    watch = nullptr;
}

static void EFIAPI watch_ended(EFI_EVENT, void*) {
    if (!file || !number || busy)
        return;
    add_step("still busy with: ", current_step());
    save();
}

void bootlog_open() {
    EFI_BOOT_SERVICES* bs = systable->BootServices;
    EFI_FILE_HANDLE dir;
    char* all;
    UINTN size = BLOCK * BLOCKS;
    uint64_t newest = 0, before;
    bool good;

    began = __rdtsc();
    bs->Stall(1000);
    ticks_per_ms = __rdtsc() - began;
    before = __rdtsc();
    dir = open_dir();
    if (!dir)
        return;
    if (EFI_ERROR(bs->AllocatePool(EfiLoaderData, size, (void**)&all)))
        return;

    EFI_STATUS Status = open_log(dir, 0);

    if (!EFI_ERROR(Status) && file_size() != size) { // a power cut while it was made
        file->Delete(file);
        file = nullptr;
        Status = EFI_NOT_FOUND;
    }
    if (Status == EFI_NOT_FOUND)
        good = make_file(dir, all);
    else
        good = file && !EFI_ERROR(file->Read(file, &size, all)) && size == BLOCK * BLOCKS;
    dir->Close(dir);

    for (size_t i = 0; good && i < BLOCKS; i++) {
        uint64_t n = block_number(&all[i * BLOCK], i);

        if (n > newest)
            newest = n;
    }
    if (good)
        look_back(all, newest);
    if (good && newest == LAST_NUMBER) {
        make_blank(all);
        good = put_at(0, all, BLOCK * BLOCKS) && !EFI_ERROR(file->Flush(file));
        newest = 0;
    }
    bs->FreePool(all);
    if (!good)
        return;

    number = newest + 1;
    spent = __rdtsc() - before;
    add("=== start ");
    add_number(number, 1);
    add(" ===\n");
    add_time();
    bootlog_fact("loader", LOADER_VERSION);
    bootlog_fact("secure boot", sig_secure_boot() ? "on" : "off");
}

void bootlog_step(std::string_view what) {
    stop_watch();
    if (!number)
        return;
    if (!file) { // Microsoft's loader came back, or the firmware refused to end
        EFI_FILE_HANDLE dir = open_dir();

        if (!dir || EFI_ERROR(open_log(dir, 0)))
            return;
    }
    if (paused)
        return;

    bool slow = spent / ticks_per_ms > MOST_MS;

    paused = slow || used + what.size() + ROOM_FOR_END > BLOCK;
    if (paused)
        what = slow ? "log pauses here: writing is too slow" : "log pauses here: no room for more";
    add_step(what, "");
    save();
}

void bootlog_long_step(std::string_view what) {
    EFI_BOOT_SERVICES* bs = systable->BootServices;

    bootlog_step(what);
    if (number && file && !EFI_ERROR(bs->CreateEvent(EVT_TIMER | EVT_NOTIFY_SIGNAL, TPL_CALLBACK, watch_ended, nullptr, &watch)))
        bs->SetTimer(watch, TimerRelative, WATCH);
}

void bootlog_fact(const char* name, std::string_view value) {
    if (!number || used + value.size() + ROOM_FOR_END > BLOCK)
        return;
    add(name);
    add(": ");
    add(value);
    add("\n");
}

void bootlog_choice(const char* options) {
    static const char subvol[] = "SUBVOL=";
    char choice[40] = "Windows", s[400], *p = s;

    while (options && *options && p < s + 300) {
        const char *value = nullptr, *end = options;

        for (; *end && *end != ' ' && *end != '/'; end++) {
            if (*end == '=' && !value)
                value = end;
        }
        if (end != options && p != s)
            *p++ = ' ';
        if (value && !strnicmp(options, subvol, sizeof(subvol) - 1)) {
            uint64_t id = 0;

            for (const char* c = value + 1; c < end; c++)
                id = (id << 4) + (*c <= '9' ? *c - '0' : (*c | 0x20) - 'a' + 10);
            dec_to_str(stpcpy(choice, "snapshot "), id);
            value = nullptr;
        }
        for (const char* c = options; c < (value ? value : end) && c < options + 60; c++)
            *p++ = *c;
        if (value)
            p = stpcpy(p, "=hidden");
        options = *end ? end + 1 : end;
    }
    bootlog_fact("choice", choice);
    bootlog_fact("options", p == s ? "none" : std::string_view(s, p - s));
}

void bootlog_error(const char* what, EFI_STATUS Status) {
    char s[200], *p;

    if (!file || !number || busy || paused || strlen(what) > 100 || ++errors > 5)
        return;
    p = stpcpy(s, what);
    p = stpcpy(p, " returned ");
    p = stpcpy(p, error_string(Status));
    bootlog_fact("error", { s, (size_t)(p - s) });
    if (begun)
        save();
}

void bootlog_end(std::string_view what, std::string_view more) {
    stop_watch();
    if (!file || !number || busy)
        return;
    add("log: ");
    add_number(writes, 1);
    add(" writes, ");
    add_number(spent / ticks_per_ms, 1);
    add(" ms\n");
    add_step(what, more);
    save();
    if (file)
        file->Close(file);
    file = nullptr;
}
