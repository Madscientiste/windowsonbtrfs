// When the loader tells Windows about Secure Boot.
#include <stdint.h>
#include <stdio.h>
#include <string>
#include <vector>
#include <efi.h>
#include "start/securebootstate.h"

// A registry with Select\Current, and the answer to one question.
static uint32_t current = 1, value_type, value;
static bool has_value;
static std::u16string opened;

static EFI_STATUS EFIAPI find_key(EFI_REGISTRY_HIVE*, HKEY, const wchar_t* path, HKEY* key) {
    opened = (const char16_t*)path;
    *key = 1;
    return opened == u"Select" || opened == u"ControlSet001\\Control\\CI\\Protected" ? EFI_SUCCESS : EFI_NOT_FOUND;
}

static EFI_STATUS EFIAPI query_value(EFI_REGISTRY_HIVE*, HKEY, const wchar_t* name, void* data, uint32_t* length, uint32_t* type) {
    std::u16string wanted = (const char16_t*)name;
    bool select = opened == u"Select";

    if (select ? wanted != u"Current" : !has_value || wanted != u"CustomKernelSignerLockedEnabled")
        return EFI_NOT_FOUND;
    *(uint32_t*)data = select ? current : value;
    *length = 4;
    *type = select ? REG_DWORD : value_type;
    return EFI_SUCCESS;
}

static int failed;

static void expect(bool good, const char* what) {
    printf("  %s: %s\n", good ? "ok" : "FAIL", what);
    failed += !good;
}

static bool choice(uint32_t set, bool exists, uint32_t type) {
    EFI_REGISTRY_HIVE hive = {};

    hive.FindKey = find_key;
    hive.QueryValue = query_value;
    current = set;
    has_value = exists;
    value_type = type;
    return has_signer_choice(&hive, 0);
}

// Whether Microsoft's loader starts it, when our driver policy is there.
static bool microsoft_starts(bool exists, uint32_t holds, uint32_t type = REG_DWORD, uint32_t set = 1) {
    EFI_REGISTRY_HIVE hive = {};

    hive.FindKey = find_key;
    hive.QueryValue = query_value;
    current = set;
    has_value = exists;
    value = holds;
    value_type = type;
    return takes_policy(&hive, 0);
}

static int lines;
void print_string(std::string_view) { lines++; }

// A small kernel, with the code that finds the policies at the given places.
static std::vector<uint8_t> kernel_with(std::vector<uint32_t> places) {
    std::vector<uint8_t> kernel(100, 0x8b);

    for (uint32_t place : places) {
        const uint8_t code[] = { 0x8b, 0x53, 0x40, 0x85, 0xd2, 0x74, 0x1f, 0x8b, 0x4b, 0x3c, 0x48,
                                 0x81, 0xc1, (uint8_t)place, (uint8_t)(place >> 8), 0, 0, 0x48, 0x03, 0xcb };

        kernel.insert(kernel.end(), std::begin(code), std::end(code));
    }
    return kernel;
}

int main() {
    LOADER_PARAMETER_CI_EXTENSION_24H2 ci;
    const auto good = kernel_with({ 0x88 });
    auto fills = [&](const std::vector<uint8_t>& kernel, uint16_t build = 26100, bool made = true, bool has = true) {
        // A copy of the exact size, so that the sanitizer sees a read past its end.
        std::vector<uint8_t> exact(kernel);

        exact.shrink_to_fit();
        lines = 0;
        return fill_secure_boot_state(ci, build, exact, made, has, true);
    };
    auto refuses = [&](const std::vector<uint8_t>& kernel) { return !fills(kernel) && lines == 1; };

    expect(choice(1, true, REG_DWORD), "the registry value exists");
    expect(!choice(1, false, REG_DWORD), "the registry value is missing");
    expect(!choice(1, true, REG_SZ), "the registry value has another type");
    expect(!choice(2, true, REG_DWORD), "the registry value is only in a control set that Windows doesn't use");

    expect(microsoft_starts(true, 1), "a Windows that accepts our policy goes to Microsoft's loader");
    expect(!microsoft_starts(true, 0), "a Windows that refuses our policy starts by our own loader");
    expect(microsoft_starts(false, 0), "a Windows without a choice goes to Microsoft's loader, and makes it there");
    expect(!microsoft_starts(true, 2) && !microsoft_starts(true, 1, REG_SZ), "an unknown choice starts by our own loader");

    expect(fills(good) && !lines, "a kernel that reads the state at 0x88 gets it");
    expect(refuses(kernel_with({ 0x90 })) && refuses(kernel_with({ 0x188 })), "a kernel that reads it elsewhere gets a line only");
    expect(refuses(kernel_with({})) && refuses({}), "a kernel without that code gets a line only");
    expect(refuses(kernel_with({ 0x88, 0x88 })), "a kernel with that code twice gets a line only");
    bool exact = true;
    for (size_t i = 100; i < good.size(); i++) {
        auto other = good;
        other[i] ^= 1;
        exact = exact && (i == 106 ? fills(other) : refuses(other)); // the length of the jump may differ
    }
    expect(exact, "a kernel with one other byte in that code gets a line only");
    bool cut = true;
    for (size_t left = 100; left < good.size(); left++)
        cut = cut && refuses({ good.begin(), good.begin() + left });
    expect(cut, "a kernel that stops inside that code gets a line only");

    expect(!fills(good, 22621) && !fills(good, 28000), "another build gets nothing");
    expect(!fills(good, 26100, false), "a Windows without the registry value gets nothing");
    expect(!fills(good, 26100, true, false), "a firmware without Secure Boot gives nothing");

    fill_secure_boot_state(ci, 26100, good, true, true, false);
    expect(ci.SecureBootPolicy.Flags == 8, "Secure Boot off");
    fill_secure_boot_state(ci, 26100, good, true, true, true);
    expect(ci.SecureBootPolicy.Flags == 9, "Secure Boot on");
    return failed != 0;
}
