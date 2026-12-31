#pragma once

#include <string.h>
#include <efi.h>
#include "reg.h"
#include "win.h"
#include "signatures/sigload.h"

#pragma pack(push, 1)

// _LOADER_PARAMETER_CI_EXTENSION of kernel 26100.8521 to 26100.10248, from the public symbols. Older ones are shorter.
typedef struct {
    uint32_t CodeIntegrityOptions;
    uint32_t Flags;
    uint64_t WhqlEnforcementDate;
    uint8_t padding1[0x2c];
    uint32_t SecureBootPolicyOffset; // counted from SecureBootPolicy
    uint32_t SecureBootPolicySize;
    uint8_t padding2[0x24];
    uint32_t CurrentRevocationListType;
    uint8_t padding3[0x1c];
    // SeSecureBootRegisterPolicy reads this. The fields that stay 0 say that there is no policy.
    struct {
        uint32_t Version;
        uint32_t Flags; // 1: Secure Boot is on, 8: the firmware has it
        uint32_t PolicyOffset;
        uint32_t PolicySize;
        uint32_t ManifestOffset;
        uint32_t ManifestSize;
    } SecureBootPolicy;
    // Each longer version moved SecureBootPolicy further back. The next one then reads zeros, which it accepts.
    uint8_t zeros[0x100];
} LOADER_PARAMETER_CI_EXTENSION_24H2;

static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, WhqlEnforcementDate) == 0x8, "LOADER_PARAMETER_CI_EXTENSION_24H2 WhqlEnforcementDate");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, SecureBootPolicyOffset) == 0x3c, "LOADER_PARAMETER_CI_EXTENSION_24H2 SecureBootPolicyOffset");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, CurrentRevocationListType) == 0x68, "LOADER_PARAMETER_CI_EXTENSION_24H2 CurrentRevocationListType");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, SecureBootPolicy) == 0x88, "LOADER_PARAMETER_CI_EXTENSION_24H2 SecureBootPolicy");

#pragma pack(pop)

static bool signer_choice_made;

// Whether Windows already wrote down if it accepts drivers that the owner of this PC signed.
static bool has_signer_choice(EFI_REGISTRY_HIVE* hive, HKEY root) {
    HKEY key;
    uint32_t set, value, type, length = sizeof(set);
    // Windows finds its CurrentControlSet with this value, not with Default.
    if (EFI_ERROR(hive->FindKey(hive, root, L"Select", &key)) ||
        EFI_ERROR(hive->QueryValue(hive, key, L"Current", &set, &length, &type)) || type != REG_DWORD)
        return false;

    wchar_t path[] = L"ControlSet00x\\Control\\CI\\Protected";
    path[12] = (set % 10) + '0';
    length = sizeof(value);
    return !EFI_ERROR(hive->FindKey(hive, root, path, &key)) &&
           !EFI_ERROR(hive->QueryValue(hive, key, L"CustomKernelSignerLockedEnabled", &value, &length, &type)) &&
           type == REG_DWORD;
}

// Fills in the block that tells Windows whether the firmware has Secure Boot on. False: Windows must not get it.
static bool fill_secure_boot_state(LOADER_PARAMETER_CI_EXTENSION_24H2& ci, uint16_t build, uint16_t revision,
                                   bool signer_choice_made, bool has_secure_boot, bool secure_boot) {
    // Revisions 8328 to 8457 look for SecureBootPolicy 8 bytes earlier, and would stop with bugcheck 0x145.
    if (build != WIN11_BUILD_24H2 || revision < 8521)
        return false;
    // With this block, ci.dll writes CustomKernelSignerLockedEnabled = 0 when that value is missing. Microsoft's
    // loader would then refuse our driver, also with our policy on the boot partition.
    if (!signer_choice_made || !has_secure_boot)
        return false;

    memset(&ci, 0, sizeof(ci));
    // What the kernel and ci.dll use without this block.
    ci.CodeIntegrityOptions = 6;
    ci.WhqlEnforcementDate = 0x1d0c991830f4000;
    // We load no list of revoked drivers. With 0 or 1, ci.dll would save an empty date for it.
    ci.CurrentRevocationListType = 2;
    ci.SecureBootPolicySize = sizeof(ci.SecureBootPolicy);
    ci.SecureBootPolicy.Version = 2;
    ci.SecureBootPolicy.Flags = secure_boot ? 9 : 8;
    return true;
}

// Windows makes its SecureBoot\State key from this.
template <typename T>
static void report_secure_boot(T& extblock, LOADER_PARAMETER_CI_EXTENSION_24H2& ci, uint16_t build, uint16_t revision) {
    if constexpr (requires { T::CodeIntegrityData; }) {
        if (!fill_secure_boot_state(ci, build, revision, signer_choice_made, sig_has_secure_boot(), sig_secure_boot()))
            return;

        extblock.CodeIntegrityData = (LOADER_PARAMETER_CI_EXTENSION*)&ci;
        extblock.CodeIntegrityDataSize = sizeof(ci);
    }
}
