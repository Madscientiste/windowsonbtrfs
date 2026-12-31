#pragma once

#include <string.h>
#include <iterator>
#include <span>
#include <efi.h>
#include "peload.h"
#include "reg.h"
#include "win.h"
#include "menu/print.h"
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
} LOADER_PARAMETER_CI_EXTENSION_24H2;

static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, WhqlEnforcementDate) == 0x8, "LOADER_PARAMETER_CI_EXTENSION_24H2 WhqlEnforcementDate");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, SecureBootPolicyOffset) == 0x3c, "LOADER_PARAMETER_CI_EXTENSION_24H2 SecureBootPolicyOffset");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, CurrentRevocationListType) == 0x68, "LOADER_PARAMETER_CI_EXTENSION_24H2 CurrentRevocationListType");
static_assert(offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, SecureBootPolicy) == 0x88, "LOADER_PARAMETER_CI_EXTENSION_24H2 SecureBootPolicy");

#pragma pack(pop)

static bool signer_choice_made;

enum class SignerChoice {
    missing,
    refuses,
    accepts,
    unreadable
};

// What Windows wrote down about drivers that the owner of this PC signed. It does so once, at its first start with
// Microsoft's loader.
static SignerChoice signer_choice(EFI_REGISTRY_HIVE* hive, HKEY root) {
    HKEY key;
    uint32_t set, value, type, length = sizeof(set);
    // Windows finds its CurrentControlSet with this value, not with Default.
    if (EFI_ERROR(hive->FindKey(hive, root, L"Select", &key)) ||
        EFI_ERROR(hive->QueryValue(hive, key, L"Current", &set, &length, &type)) || type != REG_DWORD)
        return SignerChoice::unreadable;

    wchar_t path[] = L"ControlSet00x\\Control\\CI\\Protected";
    path[12] = (set % 10) + '0';
    length = sizeof(value);
    EFI_STATUS Status = hive->FindKey(hive, root, path, &key);
    if (!EFI_ERROR(Status))
        Status = hive->QueryValue(hive, key, L"CustomKernelSignerLockedEnabled", &value, &length, &type);
    if (Status == EFI_NOT_FOUND)
        return SignerChoice::missing;
    if (EFI_ERROR(Status) || type != REG_DWORD)
        return SignerChoice::unreadable;
    return value == 1 ? SignerChoice::accepts : SignerChoice::refuses;
}

static bool has_signer_choice(EFI_REGISTRY_HIVE* hive, HKEY root) {
    SignerChoice choice = signer_choice(hive, root);
    return choice == SignerChoice::accepts || choice == SignerChoice::refuses;
}

// Whether Microsoft's loader starts this Windows with our driver policy. It stops with error 0xc0000428 when Windows
// refuses such a policy: a snapshot from before the policy, for example. Without a choice, Windows makes it now.
static bool takes_policy(EFI_REGISTRY_HIVE* hive, HKEY root) {
    SignerChoice choice = signer_choice(hive, root);
    return choice == SignerChoice::accepts || choice == SignerChoice::missing;
}

// Whether this kernel reads SecureBootPolicy where the block has it. Updates of Windows moved it twice, and a kernel
// that reads it somewhere else can stop with bugcheck 0x145.
static bool reads_our_layout(std::span<const uint8_t> kernel) {
    // In SeCodeIntegrityInitializePolicy, rbx is the block, and start is where the policies begin (-1: any byte):
    // mov edx, [rbx+0x40]; test edx, edx; je; mov ecx, [rbx+0x3c]; add rcx, start; add rcx, rbx
    static const int16_t code[] = { 0x8b, 0x53, 0x40, 0x85, 0xd2, 0x74, -1, 0x8b, 0x4b, 0x3c,
                                    0x48, 0x81, 0xc1, -1, -1, -1, -1, 0x48, 0x03, 0xcb };
    uint32_t found = 0, start = 0;

    for (size_t i = 0; i + std::size(code) <= kernel.size(); i++) {
        size_t n = 0;

        while (n < std::size(code) && (code[n] < 0 || kernel[i + n] == code[n]))
            n++;
        if (n == std::size(code)) {
            found++;
            memcpy(&start, &kernel[i + 13], sizeof(start));
        }
    }
    return found == 1 && start == offsetof(LOADER_PARAMETER_CI_EXTENSION_24H2, SecureBootPolicy);
}

// Fills in the block that tells Windows whether the firmware has Secure Boot on. False: Windows must not get it.
static bool fill_secure_boot_state(LOADER_PARAMETER_CI_EXTENSION_24H2& ci, uint16_t build,
                                   std::span<const uint8_t> kernel, bool signer_choice_made, bool has_secure_boot, bool secure_boot) {
    // With this block, ci.dll writes CustomKernelSignerLockedEnabled = 0 when that value is missing. Microsoft's
    // loader would then refuse our driver, also with our policy on the boot partition.
    if (build != WIN11_BUILD_24H2 || !signer_choice_made || !has_secure_boot)
        return false;
    if (!reads_our_layout(kernel)) {
        print_string("Windows will call Secure Boot unsupported: this loader does not know its kernel.\n");
        return false;
    }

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
static void report_secure_boot(T& extblock, LOADER_PARAMETER_CI_EXTENSION_24H2& ci, uint16_t build,
                               EFI_PE_IMAGE* kernel) {
    if constexpr (requires { T::CodeIntegrityData; }) {
        std::span bytes((const uint8_t*)kernel->Data, kernel->GetSize(kernel));

        if (!fill_secure_boot_state(ci, build, bytes, signer_choice_made, sig_has_secure_boot(), sig_secure_boot()))
            return;

        extblock.CodeIntegrityData = (LOADER_PARAMETER_CI_EXTENSION*)&ci;
        extblock.CodeIntegrityDataSize = sizeof(ci);
    }
}
