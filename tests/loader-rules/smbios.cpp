// Which firmware tables about the computer the loader hands to Windows, and what it writes for Windows.
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <string>
#include <vector>
#include "start/smbios.h"

EFI_SYSTEM_TABLE* systable;
EFI_MEMORY_DESCRIPTOR* efi_memory_map;
UINTN efi_map_size, map_desc_size = sizeof(EFI_MEMORY_DESCRIPTOR);

static int failed, lines;
void print_string(std::string_view) { lines++; }

static void expect(bool good, const char* what) { failed += !good, printf("  %s: %s\n", good ? "ok" : "FAIL", what); }

// A BIOS (type 0) whose version is its second text, a type without texts, and the end.
static const std::string good_table("\x00\x06\0\0\x01\x02Maker\0Test1.23\0\0\x20\x05\x01\0\x07\0\0\x7f\x04\x02\0\0\0", 35);

struct computer {
    std::string table = good_table;
    uint32_t type = EfiRuntimeServicesData;
    uint64_t attribute = EFI_MEMORY_RUNTIME, before = 0, skipped = 0;
    bool newer = true, older = false;
    int broken = -1;     // this byte of the entry is wrong
    bool summed = false; // and the checksum is right again
    uint16_t build = 26100;
    int acpi_broken = -1; // this byte of the list of ACPI tables is wrong
    uint8_t acpi = 2;     // its version
    std::u16string vendor = u"EDK II";
};

static LOADER_PARAMETER_EXTENSION_WIN11_24H2 block;
static SMBIOS3_TABLE_HEADER entry, given;
static bios_lines texts;
static uint64_t place;

static bool hands_over(const computer& c) {
    // The table ends where a forbidden page starts. The entry of version 2 only has 32 bits for its address.
    static char* low = (char*)mmap(nullptr, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_32BIT, -1, 0);
    mprotect(low + 4096, 4096, PROT_NONE);
    place = (uint64_t)low + 4096 - c.table.size();
    memcpy((void*)place, c.table.data(), c.table.size());
    std::vector<uint8_t> three(0x18), two(0x20);
    auto fix = [](std::vector<uint8_t>& e, size_t at, size_t size) { e[at] -= byte_sum(e.data(), size); };

    given = { { '_', 'S', 'M', '3', '_' }, 0, 0x18, 3, 4, 5, 1, 0, (uint32_t)c.table.size(), place };
    memcpy(three.data(), &given, 0x18);
    fix(three, 5, 0x18);
    memcpy(&given, three.data(), 0x18);

    SMBIOS_TABLE_HEADER old = { { '_', 'S', 'M', '_' }, 0, 0x1f, 2, 8, 0, 0, {}, { '_', 'D', 'M', 'I', '_' }, 0, (uint16_t)c.table.size(), (uint32_t)place, 3, 0 };
    memcpy(two.data(), &old, 0x1f);
    fix(two, 4, 0x1f);
    if (c.broken >= 0)
        (c.newer ? three : two)[c.broken] ^= 1;
    if (c.summed)
        fix(three, 5, 0x18), fix(two, 4, 0x1f);

    std::vector<uint8_t> xsdt(52), other(36), fadt(36);
    uint64_t parts[] = { (uint64_t)other.data(), (uint64_t)fadt.data() };
    RSDP_DESCRIPTOR rsdp = { .revision = c.acpi, .xsdt_physical_address = (uint64_t)xsdt.data() };
    memcpy(xsdt.data(), "XSDT\x34", 5);
    memcpy(&xsdt[36], parts, 16);
    fix(xsdt, 9, 52);
    memcpy(&fadt[0], "FACP\0\0\0\0\0\0TESTER........\x30\x12", 26);
    if (c.acpi_broken >= 0)
        xsdt[c.acpi_broken] ^= 1;
    if (c.summed)
        fix(xsdt, 9, 52);

    EFI_CONFIGURATION_TABLE tables[3] = { { ACPI_20_TABLE_GUID, &rsdp } };
    EFI_SYSTEM_TABLE st = { .FirmwareVendor = (CHAR16*)c.vendor.c_str(), .FirmwareRevision = 0x1000a, .NumberOfTableEntries = 1 };
    if (c.older)
        tables[st.NumberOfTableEntries++] = { SMBIOS_TABLE_GUID, two.data() };
    if (c.newer)
        tables[st.NumberOfTableEntries++] = { SMBIOS3_TABLE_GUID, three.data() };
    st.ConfigurationTable = tables;
    systable = &st;
    uint64_t start = (uint64_t)low - c.skipped;
    EFI_MEMORY_DESCRIPTOR map[] = { { EfiConventionalMemory, 0, start - 4096, 0, 1 + c.before, 0 },
                                    { c.type, 0, start, 0, 1, c.attribute } };
    efi_memory_map = map;
    efi_map_size = sizeof(map);

    memset(&block, 0, sizeof(block));
    lines = 0;
    report_smbios(block, entry, texts, c.build);
    return block.SMBiosEPSHeader == &entry;
}

static bool refuses(const computer& c) { return !hands_over(c) && !block.SMBiosEPSHeader && !block.SmbiosVersion.Buffer && lines == 1; }

static std::u16string told(const UNICODE_STRING& s = block.SmbiosVersion) { return { (const char16_t*)s.Buffer, s.Length / 2u }; }

int main() {
    bool all;
    expect(hands_over({}) && !memcmp(&entry, &given, 0x18) && !lines && told() == u"Test1.23", "version 3 arrives unchanged");
    expect(hands_over({ .older = true }) && entry.MajorVersion == 3, "with both entries, version 3 counts");
    expect(hands_over({ .newer = false, .older = true }) && !memcmp(entry.Signature, "_SM3_", 5) && entry.Length == 0x18 &&
               entry.MajorVersion == 2 && entry.MinorVersion == 8 && entry.StructureTableAddress == place &&
               entry.StructureTableMaximumSize == good_table.size() && !byte_sum(&entry, 0x18),
           "version 2 arrives in the form of version 3");
    hands_over({});
    expect(told(block.AcpiBiosVersion) == u"TESTER - 1230" && told(block.EfiVersion) == u"EDK II - 1000A", "Windows gets the names of the firmware");
    all = hands_over({ .vendor = std::u16string(118, 'x') }) && told(block.EfiVersion).empty();
    for (const computer& c : { computer{ .summed = true, .acpi_broken = 0 }, { .acpi_broken = 40 }, { .acpi = 0 } })
        all = all && hands_over(c) && told(block.AcpiBiosVersion).empty();
    expect(all, "a damaged list of ACPI tables, or a name that is too long, stays out");
    expect(refuses({ .newer = false }), "a firmware without the table gives a line only");
    expect(!hands_over({ .build = 22621 }) && !lines, "another build gets nothing");

    all = true;
    for (int i = 0; i < 0x1f; i++)
        all = all && refuses({ .newer = false, .older = true, .broken = i }) && (i >= 0x18 || refuses({ .broken = i }));
    for (int i : { 0, 1, 2, 3, 4, 6 })
        all = all && refuses({ .broken = i, .summed = true });
    for (int i : { 0, 1, 2, 3, 5, 16, 17, 18, 19, 20 })
        all = all && refuses({ .newer = false, .older = true, .broken = i, .summed = true });
    expect(all, "an entry with one wrong byte is refused, also with a right checksum");

    all = true;
    for (size_t size = 0; size < good_table.size(); size++) // 22 and 29: whole parts, without the end mark
        all = all && hands_over({ .table = good_table.substr(0, size) }) == (size == 22 || size == 29);
    expect(all, "a table that stops inside a part is refused");
    expect(hands_over({ .table = good_table + "xxxxx" }), "what follows the end mark doesn't count");
    auto small = good_table, no_text = good_table;
    small[1] = 3;
    no_text[5] = 9;
    expect(refuses({ .table = small }), "a part shorter than its own head is refused");
    expect(hands_over({ .table = no_text }) && told().empty(), "a version text that doesn't exist stays empty");
    auto text = std::string("\0\x06\0\0\0\x01", 6) + std::string(129, 'x') + std::string("\0\0", 2);
    expect(hands_over({ .table = text }) && told().empty(), "a version text that is too long stays out");

    all = refuses({ .before = 1 });
    for (uint32_t type : { EfiReservedMemoryType, EfiACPIReclaimMemory, EfiACPIMemoryNVS, EfiBootServicesData, EfiConventionalMemory })
        all = all && hands_over({ .type = type, .attribute = 0 }) == (type != EfiBootServicesData && type != EfiConventionalMemory);
    expect(all, "a table in memory that Windows reuses, or partly, is refused");
    expect(refuses({ .skipped = 8192 }) && refuses({ .table = good_table + std::string(4000, 0), .skipped = 32 }),
           "a table outside the memory map, or partly, is refused");
    return failed != 0;
}
