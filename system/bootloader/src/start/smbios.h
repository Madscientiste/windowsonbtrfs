#pragma once

#include <algorithm>
#include <iterator>
#include <string.h>
#include <string_view>
#include <efi.h>
#include "misc.h"
#include "win.h"
#include "x86.h"
#include "menu/print.h"

// The firmware's table about the computer: its maker, its model, the version of its BIOS.
extern EFI_MEMORY_DESCRIPTOR* efi_memory_map;
extern UINTN efi_map_size, map_desc_size;
static_assert(sizeof(SMBIOS3_TABLE_HEADER) == 0x18, "SMBIOS3_TABLE_HEADER has incorrect size.");
static_assert(offsetof(SMBIOS_TABLE_HEADER, StructureTableAddress) == 0x18, "SMBIOS_TABLE_HEADER StructureTableAddress");

static uint8_t byte_sum(const void* data, size_t length) {
    uint8_t sum = 0;
    for (size_t i = 0; i < length; i++)
        sum += ((const uint8_t*)data)[i];
    return sum;
}

static const void* firmware_table(const EFI_GUID& guid) {
    for (UINTN i = 0; i < systable->NumberOfTableEntries; i++) {
        if (!memcmp(&systable->ConfigurationTable[i].VendorGuid, &guid, sizeof(guid)))
            return systable->ConfigurationTable[i].VendorTable;
    }
    return nullptr;
}

// Windows maps the table by its physical address long after the start, so it must not be in memory that Windows reuses.
// An address in no memory at all is refused too, so this comes before each read of an address that a table holds.
static bool stays_in_memory(uint64_t start, uint64_t size) {
    uint64_t kept = 0;
    for (UINTN i = 0; i < efi_map_size / map_desc_size; i++) {
        auto desc = (const EFI_MEMORY_DESCRIPTOR*)((const uint8_t*)efi_memory_map + (i * map_desc_size));
        uint64_t from = std::max<uint64_t>(start, desc->PhysicalStart);
        uint64_t to = std::min<uint64_t>(start + size, desc->PhysicalStart + (desc->NumberOfPages * EFI_PAGE_SIZE));

        if (from < to && !(desc->Attribute & EFI_MEMORY_RUNTIME) && desc->Type != EfiReservedMemoryType &&
            desc->Type != EfiACPIReclaimMemory && desc->Type != EfiACPIMemoryNVS)
            return false;
        kept += from < to ? to - from : 0;
    }
    return start >= EFI_PAGE_SIZE && size && kept == size; // an empty entry points to the first page
}

// Goes through the whole table, and finds the BIOS version and the computer's own ID in it. False: the table is damaged.
static bool read_structures(std::string_view table, std::string_view& bios_version, std::string_view& id) {
    while (table.size() >= 4) {
        uint8_t type = table[0], length = table[1];
        size_t end = length < 4 ? table.npos : table.find(std::string_view("\0", 2), length);

        if (end == table.npos)
            return false;
        if (type == 0 && length > 5 && bios_version.empty()) {
            std::string_view strings(&table[length], end - length); // substr() needs a library that we don't have

            for (uint8_t number = table[5]; number; number--) {
                bios_version = { strings.data(), std::min(strings.find('\0'), strings.size()) };
                strings.remove_prefix(std::min(bios_version.size() + 1, strings.size()));
            }
        }
        if (type == 1 && length >= 8 + sizeof(GUID) && id.empty())
            id = { &table[8], sizeof(GUID) };
        if (type == 127) // the end of the table
            return true;
        table.remove_prefix(end + 2);
    }
    return table.empty();
}

// Windows only knows the entry of version 3. For a firmware with only the older one, this writes the same facts in the
// new form, as winload does.
static bool read_smbios(SMBIOS3_TABLE_HEADER& entry, std::string_view& bios_version, std::string_view& id) {
    if (auto newer = (const SMBIOS3_TABLE_HEADER*)firmware_table(SMBIOS3_TABLE_GUID)) {
        if (memcmp(newer->Signature, "_SM3_", 5) || newer->Length != sizeof(entry) || byte_sum(newer, sizeof(entry)))
            return false;
        memcpy(&entry, newer, sizeof(entry));
    } else {
        auto older = (const SMBIOS_TABLE_HEADER*)firmware_table(SMBIOS_TABLE_GUID);
        if (!older || memcmp(older->Signature, "_SM_", 4) || memcmp(older->Signature2, "_DMI_", 5) ||
            older->Length < 0x1f || byte_sum(older, older->Length))
            return false;
        entry = { { '_', 'S', 'M', '3', '_' }, 0, sizeof(entry), older->MajorVersion, older->MinorVersion, 0, 1, 0, older->StructureTableLength, older->StructureTableAddress };
        entry.Checksum = -byte_sum(&entry, sizeof(entry));
    }

    return stays_in_memory(entry.StructureTableAddress, entry.StructureTableMaximumSize) &&
           read_structures({ (const char*)(uintptr_t)entry.StructureTableAddress, entry.StructureTableMaximumSize },
                           bios_version, id);
}

// The ACPI table that names the maker of the firmware. A bad entry in the list of tables is skipped.
static const uint8_t* find_fadt() {
    auto rsdp = (const RSDP_DESCRIPTOR*)firmware_table(ACPI_20_TABLE_GUID);
    uint64_t list = rsdp && rsdp->revision >= 2 ? rsdp->xsdt_physical_address : 0, table;
    auto xsdt = (const uint8_t*)(uintptr_t)list;
    uint32_t length;
    if (!stays_in_memory(list, 36) || memcmp(xsdt, "XSDT", 4))
        return nullptr;
    memcpy(&length, xsdt + 4, sizeof(length));
    if (length > 0x10000 || !stays_in_memory(list, length) || byte_sum(xsdt, length)) // 64 KB holds 8000 tables
        return nullptr;

    for (size_t at = 36; at + sizeof(table) <= length; at += sizeof(table)) {
        memcpy(&table, xsdt + at, sizeof(table));
        if (stays_in_memory(table, 28) && !memcmp((const void*)(uintptr_t)table, "FACP", 4))
            return (const uint8_t*)(uintptr_t)table;
    }
    return nullptr;
}

typedef wchar_t bios_lines[3][128];

// Writes TEXT, or "TEXT - REVISION". A line that doesn't fit stays out.
template <typename C>
static void write_line(UNICODE_STRING& line, wchar_t (&out)[128], const C* text, size_t length, const void* revision) {
    size_t n = 0;
    uint32_t value;
    for (; n < length && text[n]; n++) {
        if (n == std::size(out) - 11)
            return;
        out[n] = text[n];
    }
    if (revision) {
        memcpy(&value, revision, sizeof(value));
        n = std::copy_n(L" - ", 3, out + n) - out;
        for (int shift = 28; shift >= 0; shift -= 4) {
            if (value >> shift || !shift)
                out[n++] = L"0123456789ABCDEF"[value >> shift & 15];
        }
    }
    line = { (uint16_t)(n * sizeof(wchar_t)), (uint16_t)(n * sizeof(wchar_t)), out };
}

template <typename T>
static void report_smbios(T& extblock, SMBIOS3_TABLE_HEADER& entry, bios_lines& lines, uint16_t build) {
    if constexpr (std::is_same_v<decltype(T::SMBiosEPSHeader), SMBIOS3_TABLE_HEADER*>) {
        std::string_view version, id;
        if (build != WIN11_BUILD_24H2)
            return;
        if (!read_smbios(entry, version, id)) {
            print_string("Windows will not know the model of this computer: the firmware's table is missing, damaged, or in memory that Windows reuses.\n");
            return;
        }
        extblock.SMBiosEPSHeader = &entry;
        // Windows keeps settings for each ID (HKLM\SYSTEM\HardwareConfig). All ones: the firmware has none.
        if (id.find_first_not_of('\xff') != id.npos)
            memcpy(&extblock.HardwareConfigurationId, id.data(), id.size());

        // Windows keeps these three lines as SystemBiosVersion, and takes the name of the BIOS from the second one.
        if (auto fadt = find_fadt())
            write_line(extblock.AcpiBiosVersion, lines[0], fadt + 10, 6, fadt + 24);
        write_line(extblock.SmbiosVersion, lines[1], (const uint8_t*)version.data(), version.size(), nullptr);
        if (systable->FirmwareVendor)
            write_line(extblock.EfiVersion, lines[2], systable->FirmwareVendor, SIZE_MAX, &systable->FirmwareRevision);
    }
}
