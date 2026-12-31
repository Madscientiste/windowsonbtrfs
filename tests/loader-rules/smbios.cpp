// Which firmware tables about the computer the loader hands to Windows, and what it writes for Windows.
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <random>
#include <string>
#include <vector>
#include "start/smbios.h"

EFI_SYSTEM_TABLE* systable;
EFI_MEMORY_DESCRIPTOR* efi_memory_map;
UINTN efi_map_size, map_desc_size = 48; // larger than the structure, as real firmware has it

using namespace std::string_literals;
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
    uint32_t acpi_type = EfiACPIReclaimMemory, acpi_length = 52, revision = 0x1000a;
    uint64_t first = 0;   // the entry before the right one
    int at_end = 0;       // this many bytes of the right table are left before a forbidden page
    bool list_lost = false, named = true, no_acpi = false, right_first = false;
    bool roomy = false; // the list has 68 KB of memory
    std::u16string vendor = u"EDK II";
};

static LOADER_PARAMETER_EXTENSION_WIN11_24H2 block;
static SMBIOS3_TABLE_HEADER entry, given;
static bios_lines texts;
static uint64_t place;

static bool hands_over(const computer& c) {
    // The table ends where a forbidden page starts. The entry of version 2 only has 32 bits for its address.
    static char* low = (char*)mmap(nullptr, 16384, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_32BIT, -1, 0);
    mprotect(low + 4096, 4096, PROT_NONE);
    mprotect(low + 12288, 4096, PROT_NONE);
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

    auto acpi = (uint8_t*)low + 8192, fadt = acpi + 4096 - (c.at_end ? c.at_end : 28);
    memset(acpi, 0, 4096);
    std::vector<uint8_t> xsdt(52);
    uint64_t parts[] = { c.first, (uint64_t)fadt };
    if (c.right_first)
        std::swap(parts[0], parts[1]);
    alignas(4096) static uint8_t large[0x11000];
    auto list = c.roomy ? large : acpi;
    RSDP_DESCRIPTOR rsdp = { .revision = c.acpi, .xsdt_physical_address = c.list_lost ? (uint64_t)low + 4096 : (uint64_t)list };
    memcpy(xsdt.data(), "XSDT", 4);
    memcpy(&xsdt[4], &c.acpi_length, 4);
    memcpy(&xsdt[36], parts, 16);
    fix(xsdt, 9, std::min(c.acpi_length, 52u));
    if (c.acpi_broken >= 0)
        xsdt[c.acpi_broken] ^= 1;
    if (c.summed)
        fix(xsdt, 9, 52);
    memcpy(list, xsdt.data(), 52);
    memcpy(fadt, "FACP\0\0\0\0\0\0TESTER........\x30\x12\0\0", c.at_end ? c.at_end : 28);

    EFI_CONFIGURATION_TABLE tables[3] = { { ACPI_20_TABLE_GUID, &rsdp } };
    EFI_SYSTEM_TABLE st = { .FirmwareVendor = c.named ? (CHAR16*)c.vendor.c_str() : nullptr, .FirmwareRevision = c.revision, .NumberOfTableEntries = !c.no_acpi };
    if (c.older)
        tables[st.NumberOfTableEntries++] = { SMBIOS_TABLE_GUID, two.data() };
    if (c.newer)
        tables[st.NumberOfTableEntries++] = { SMBIOS3_TABLE_GUID, three.data() };
    st.ConfigurationTable = tables;
    systable = &st;
    uint64_t start = (uint64_t)low - c.skipped;
    struct {
        EFI_MEMORY_DESCRIPTOR it;
        uint64_t newer;
    } map[] = { { { EfiConventionalMemory, 0, start - 4096, 0, 1 + c.before, 0 }, ~0ull },
                { { c.type, 0, start, 0, 1, c.attribute }, ~0ull },
                { { c.acpi_type, 0, (uint64_t)acpi, 0, 1, 0 }, ~0ull },
                { { EfiReservedMemoryType, 0, (uint64_t)large, 0, 17, 0 }, ~0ull },
                { { EfiReservedMemoryType, 0, 0, 0, 1, 0 }, ~0ull } };
    static_assert(sizeof(map[0]) == 48);
    efi_memory_map = &map[0].it;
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
               entry.MajorVersion == 2 && entry.MinorVersion == 8 && entry.EntryPointRevision == 1 && entry.StructureTableAddress == place &&
               entry.StructureTableMaximumSize == good_table.size() && !byte_sum(&entry, 0x18),
           "version 2 arrives in the form of version 3");
    hands_over({});
    expect(told(block.AcpiBiosVersion) == u"TESTER - 1230" && told(block.EfiVersion) == u"EDK II - 1000A", "Windows gets the names of the firmware");
    all = hands_over({ .vendor = std::u16string(118, 'x') }) && told(block.EfiVersion).empty();
    for (const computer& c : { computer{ .summed = true, .acpi_broken = 0 }, { .acpi_broken = 40 }, { .acpi = 0 } })
        all = all && hands_over(c) && told(block.AcpiBiosVersion).empty();
    expect(all, "a damaged list of ACPI tables, or a name that is too long, stays out");
    auto maker = [](const computer& c) { return hands_over(c) && !lines ? told(block.AcpiBiosVersion) : u"no table"; };
    all = true;
    for (uint32_t type : { EfiReservedMemoryType, EfiACPIReclaimMemory, EfiACPIMemoryNVS, EfiBootServicesData, EfiConventionalMemory })
        all = all && maker({ .acpi_type = type }) == (type == EfiBootServicesData || type == EfiConventionalMemory ? u"" : u"TESTER - 1230");
    expect(all, "the maker's name is read in the memory where firmware keeps ACPI tables");
    all = true;
    for (uint64_t first : std::vector<uint64_t>{ 0, 1, place + 4096, 0x7fffffff0000, 0xdead000000000000, ~0ull, ~0ull - 27 })
        all = all && maker({ .first = first }) == u"TESTER - 1230";
    expect(all, "an entry that is empty or points nowhere is skipped");
    expect(maker({ .right_first = true }) == u"TESTER - 1230", "the first entry counts too");
    expect(maker({ .no_acpi = true }).empty(), "a firmware without ACPI tables gives no name");
    expect(maker({ .acpi_length = 0x10000, .roomy = true }) == u"TESTER - 1230" && maker({ .acpi_length = 0x10001, .roomy = true }).empty(),
           "a list over 64 KB is refused");
    all = maker({ .list_lost = true }).empty() && maker({ .at_end = 27 }).empty() && maker({ .at_end = 4 }).empty();
    for (uint32_t length : { 0u, 4u, 35u, 36u, 44u, 51u, 4097u, 0x10000034u, ~0u })
        all = all && maker({ .acpi_length = length }).empty();
    expect(all, "a list or a table that is cut off, or in no memory, gives no name");
    expect(hands_over({ .named = false }) && told(block.EfiVersion).empty(), "a firmware without a name gives no line");
    expect(hands_over({ .revision = 0 }) && told(block.EfiVersion) == u"EDK II - 0", "a revision of 0 is a number too");

    std::mt19937_64 random(1);
    std::vector<uint64_t> places = { 0, place, place + 4000, (place | 4095) + 1 + 4096, (place | 4095) + 1 + 8192, ~0ull };
    int found = 0;
    all = true;
    for (int i = 0; i < 100000; i++) {
        computer c = { .acpi_type = (uint32_t)(random() % 16), .first = places[random() % places.size()] + random() % 64 - 32 };
        if (random() % 2)
            c.first = random() >> random() % 64;
        if (random() % 2)
            c.acpi_length = random() >> random() % 64;
        if (random() % 4 == 0)
            c.at_end = 1 + random() % 27;
        if (random() % 4 == 0)
            c.acpi_broken = random() % 52, c.summed = random() % 2;
        auto name = maker(c);
        found += name == u"TESTER - 1230";
        all = all && (name.empty() || name == u"TESTER - 1230");
    }
    expect(all && found > 1000 && found < 99000, "100000 random lists never stop the start, and Windows still gets the table");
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
    no_text[5] = 4;
    expect(refuses({ .table = small }), "a part shorter than its own head is refused");
    expect(hands_over({ .table = no_text }) && told().empty(), "a version text that doesn't exist stays empty");
    auto other = std::string("\x01\x06\0\0\0\x01Other\0\0", 13);
    expect(hands_over({ .table = other + good_table }) && told() == u"Test1.23" && hands_over({ .table = good_table.substr(0, 22) + "\0\x06\0\0\0\x01Second\0\0"s }) &&
               told() == u"Test1.23",
           "the version comes from the first BIOS part only");
    expect(hands_over({ .table = std::string("\0\x05\0\0\x01\x01No\0\0", 10) }) && told().empty(), "a BIOS part too short for a version has none");
    auto text = std::string("\0\x06\0\0\0\x01", 6) + std::string(129, 'x') + std::string("\0\0", 2);
    expect(hands_over({ .table = text }) && told().empty(), "a version text that is too long stays out");

    // A system part (type 1) of SIZE bytes, with an ID made of ONE byte.
    auto system = [](size_t size, char one) { return std::string("\x01") + (char)size + std::string(6, 0) + std::string(size - 8, one) + std::string("\0", 2); };
    auto board = system(27, 'c');
    board[0] = 4;
    auto id = [](const std::string& table) { return hands_over({ .table = table }) ? std::string((char*)&block.HardwareConfigurationId, 16) : "no table"; };
    std::string none(16, 0);
    expect(id(board + system(24, 'a') + system(27, 'b') + good_table) == std::string(16, 'a') && id(system(23, 'a') + system(27, 'b')) == std::string(16, 'b'),
           "Windows gets the computer's own ID, from the first part that has one");
    expect(id(good_table) == none && id(system(27, 0)) == none && id(system(27, '\xff')) == none, "a firmware without an ID gives none");
    expect(refuses({ .table = system(27, 'a') + "x" }) && !memcmp(&block.HardwareConfigurationId, none.data(), 16), "a damaged table gives no ID");

    all = refuses({ .before = 1 });
    for (uint32_t type : { EfiReservedMemoryType, EfiACPIReclaimMemory, EfiACPIMemoryNVS, EfiBootServicesData, EfiConventionalMemory })
        all = all && hands_over({ .type = type, .attribute = 0 }) == (type != EfiBootServicesData && type != EfiConventionalMemory);
    expect(all, "a table in memory that Windows reuses, or partly, is refused");
    expect(refuses({ .skipped = 8192 }) && refuses({ .table = good_table + std::string(4000, 0), .skipped = 32 }),
           "a table outside the memory map, or partly, is refused");
    return failed != 0;
}
