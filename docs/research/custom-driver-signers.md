# Trusting our own driver signature under Secure Boot

Microsoft's boot loader refuses a driver that Microsoft did not sign. Since the April 2026 update,
Windows 11 24H2 and later lets the owner of the PC's Secure Boot keys add driver signers. Microsoft calls it
[custom kernel signers](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/design/custom-kernel-signers).
It works on every edition except Home.

## What we proved in the lab (2026-12-28)

Windows 11 Pro, build 26300, on btrfs. Microsoft's own loader starts it, and our loader only hands over.

| Check | Result |
| --- | --- |
| Secure Boot on, test mode off, driver signed with our own certificate | starts |
| The same, with memory integrity and Hyper-V turned on | starts, and both run |
| The same disk, with a policy that Windows could not read | refused, error `0xc0000428` |
| A new installation, with the policy there from the first start | accepted, and the value below is 1 |
| Snapshots, and hibernation with power cuts | pass |
| The policy file removed from the boot partition | our own loader starts Windows |

The keys were the lab's own. Nothing was tried on a real computer.

## How it works

1. A policy file lists the certificates that may sign drivers. Ours is Microsoft's `DefaultWindows_Enforced.xml`
   plus our driver's certificate.
2. The PC's platform key signs that file. The KEK, the second key of the Secure Boot chain, should also work.
   The loader has a check for it, but we did not test it.
3. The file goes on the boot partition, in `EFI/Microsoft/Boot/CiPolicies/Active/{POLICY-ID}.cip`.
4. At the start, Microsoft's loader checks the file against the firmware's keys, and then accepts our driver.

## What to know before building on it

- **Signature format:** `openssl cms` writes format version 3, and Windows then sees an empty policy. It must be
  version 1. `system/driver/policy/make.sh` does this.
- **Policy options:** a signed policy needs an update signer, and must drop the options "unsigned policy" (6)
  and "allow supplemental policies" (17). We also drop option 0, so the policy only covers drivers.
- **The first start decides:** Windows writes `CustomKernelSignerLockedEnabled` under
  `HKLM\SYSTEM\CurrentControlSet\Control\CI\Protected` when it does not exist yet. If no policy is there at that
  moment, it writes 0, and the feature stays off until a reset or a new installation. We read this in `ci.dll`.
- **Our own loader never triggers that:** in a Windows that only ever started with our loader, the value does not
  exist. The test above started from such a Windows.
- **Removing the policy:** Microsoft warns that Windows no longer starts when a signed policy disappears without
  a valid replacement. Turning Secure Boot off in the firmware is the way back in.
- **Other drivers:** with this policy, Windows refuses drivers that neither Microsoft nor we signed. Old drivers
  with only a vendor's signature are the likely victims.

## Not tested

- A new version of the policy, and turning Secure Boot off as the way back in.
- A policy signed with only the KEK.
