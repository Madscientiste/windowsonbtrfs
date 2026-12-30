// When the loader tells Windows about Secure Boot, and what an older or a newer kernel would read there.
#include <stdint.h>
#include <stdio.h>
#include <string>
#include <efi.h>
#include "start/securebootstate.h"

// A registry with Select\Current, and the answer to one question.
static uint32_t current = 1, value_type;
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
    *(uint32_t*)data = select ? current : 0;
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

int main() {
    LOADER_PARAMETER_CI_EXTENSION_24H2 ci;
    auto fills = [&](uint16_t build, uint16_t revision, bool made = true, bool has = true) {
        return fill_secure_boot_state(ci, build, revision, made, has, true);
    };

    expect(choice(1, true, REG_DWORD), "the registry value exists");
    expect(!choice(1, false, REG_DWORD), "the registry value is missing");
    expect(!choice(1, true, REG_SZ), "the registry value has another type");
    expect(!choice(2, true, REG_DWORD), "the registry value is only in a control set that Windows doesn't use");

    expect(!fills(26100, 8246) && !fills(26100, 8328) && !fills(26100, 8457), "kernels before 26100.8521 get nothing");
    expect(fills(26100, 8521) && fills(26100, 10248), "kernels from 26100.8521 get the state");
    expect(!fills(22621, 8521) && !fills(28000, 8521), "another build gets nothing");
    expect(!fills(26100, 8521, false), "a Windows without the registry value gets nothing");
    expect(!fills(26100, 8521, true, false), "a firmware without Secure Boot gives nothing");

    fill_secure_boot_state(ci, 26100, 8521, true, true, false);
    expect(ci.SecureBootPolicy.Flags == 8, "Secure Boot off");
    fill_secure_boot_state(ci, 26100, 8521, true, true, true);
    expect(ci.SecureBootPolicy.Flags == 9, "Secure Boot on");

    // The kernel stops when only one of the policy's place and size is 0. They are at 8 and 12 of what it reads.
    bool accepted = true;
    for (size_t at = 0x88; at <= 0x180; at += 4) {
        auto policy = (const uint32_t*)((const uint8_t*)&ci + at);
        accepted = accepted && !policy[2] && !policy[3];
    }
    expect(accepted, "a kernel with a longer block reads no policy");
    return failed != 0;
}
