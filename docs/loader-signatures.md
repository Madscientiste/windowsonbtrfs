# Signature checks in the boot loader

With Secure Boot on, the firmware only starts a boot loader that a trusted key signed. Our loader then
loads the Windows kernel, about 115 drivers, and our btrfs driver. Before this change it checked none of
them, so one changed driver on the disk got full control of Windows.

The loader now checks the signature of every program it loads. A program that fails is not loaded, and
Windows does not start. With Secure Boot off, nothing is checked, as before.

## What the loader checks

Windows programs are signed with Authenticode: a signed hash of the file, stored at the end of the file.
The loader checks four things for each program:

1. The hash in the signature matches the file.
2. The signature was made with the key of the signer's certificate.
3. That certificate leads to one that the loader trusts.
4. The signer's certificate is allowed to sign code.

The check runs on the bytes read from the disk, before the loader reads the program's own headers.

A good signature inside the file is enough. Without one, the loader looks for the file's hash in the
catalog files of `System32\CatRoot`. A catalog is a signed list of file hashes. The loader checks the
catalog's own signature in the same way. A catalog also counts when the file has a signature inside
that the loader can't read.

A driver can carry two signatures, with the second one stored inside the first. Signing tools do that
when the first one is SHA-1, for old Windows. The loader reads both, and one good signature is enough.

## Which boot files need a catalog

None, on the Windows 11 of the lab (kernel 26100.10248). This was measured on the VM's disk:

- **Boot files:** 117 programs. That is the kernel, the 96 boot drivers of the registry, and all they
  import. Each one has a good signature inside.
- **All drivers:** 422 files in `System32\drivers`. Of these, 251 are signed inside, and 170 only through
  a catalog. None of those 170 is a boot driver.
- **The stock WinBtrfs 1.10:** refused. Its certificate leads to an old Microsoft root for drivers of
  other companies, which the loader does not trust.

The catalog path is still there, for a driver that someone makes a boot driver later. Microsoft's
rules ask for a signature inside every boot driver, so this should stay rare. It is slow: the folder
holds 3037 catalogs, 76 MB. The loader reads them one by one and looks for the hash. It keeps a catalog
that was useful in memory, and tries it first for the next file.

## What the loader trusts

- **Microsoft Root Certificate Authority 2010**, for Windows. Its SHA-1 is
  `3B1EFD3A66EA28B16697394703A72CA340A05BD5`. The kernel's certificate leads to it, and so do drivers of
  other companies that Microsoft signed. The file is `system/bootloader/src/signatures/keys/microsoft-root-2010.pem`.
- **The certificate of our btrfs driver.** `system/bootloader/build.sh` puts it into the loader. The default is
  the lab's test certificate. `DRIVER_CERT=FILE` gives another one, for your own key.

Both are inside the loader, so the firmware's check of the loader covers them. Only RSA keys of 2048
bits or more and SHA-256, SHA-384 or SHA-512 are accepted. SHA-1 signatures are refused. The signer's
certificate must list code signing among its uses. A certificate with no list of uses is refused.

The build runs `system/bootloader/src/signatures/keys/check-driver-cert.sh` on `DRIVER_CERT`, and fails for a certificate that
these rules refuse. Otherwise the loader would build fine, and then refuse our driver at every start.
A certificate that the loader can't read is left out, and the others stay trusted.

The loader does not look at the dates of certificates. The certificate that signed this kernel is valid
from August 2026 to August 2027, and Windows must still start after that. The clock of a computer is
also easy to change.

## Start options

`freeldr.ini` gives Windows its start options, and nobody signs that file. Some options turn off
Windows' own checks. `TESTSIGNING` is one: Windows then loads drivers that anyone signed.

The Windows kernel looks for each option anywhere in the text. This was read in the code of kernel
26100.10248: it makes the text upper case, then searches it for about seventy words. So `X=TESTSIGNING`
turns test mode on too, and a list of bad words can't keep up with seventy options.

With Secure Boot on, the loader does the opposite. A word passes only when all of it is on a short list.
The loader blanks every other word, and says so on the screen.

- **The list:** `BASEVIDEO`, `BOOTLOG`, `CHECKSIGNATURES`, `MSLOADER`, `NOGUIBOOT`, `NORESUME`,
  `SAFEBOOT:MINIMAL`, `SAFEBOOT:NETWORK`, `SOS`, and `SUBVOL=` followed by a snapshot's number.
- **What is lost:** a harmless option that is not on the list is ignored too, such as `NOEXECUTE=OPTIN`.
  Quibble's own `KERNEL=`, `HAL=` and `DEBUGPORT=` are ignored as well. To allow one more option, add it
  to `safe_options` in `system/bootloader/src/signatures/sigcheck.cpp`.

## What Windows is told about Secure Boot

At each start, the loader reads the state from the firmware and passes it to the Windows kernel. Windows makes
`HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State` from it. Programs that ask the kernel get the same answer.

- **Only the state:** the loader doesn't have Microsoft's Secure Boot policy, and tells Windows that there is none.
- **Only a kernel that looks in the right place:** Windows updates moved this data twice, and a kernel that finds other
  data there can crash with code 0x145. The loader looks for the kernel's own instruction that holds the place. It
  passes the state only when it finds that instruction once, with the place 0x88. Otherwise it prints a line, and
  Windows says "Unsupported". Other builds than 26100 get nothing.

  | Kernel | Place | Size of the block |
  | --- | --- | --- |
  | up to 26100.8246 | 0x70 | 0x78 |
  | 26100.8328 to 26100.8457 | 0x80 | 0x88 |
  | 26100.8521 to 26100.10248 | 0x88 | 0x90 |

- **What the check can't see:** an update could keep the place and change what the data means. Windows could then stop
  at each start with our loader, also with the backup start or with Secure Boot off. Two ways out: start a snapshot from
  before the update, or put an older loader back from Linux, in `EFI/WindowsOnBtrfs` on the boot partition. It must be
  one from before the loader passed this state: one with which Windows says "Unsupported".
- **Not in every Windows:** the loader passes nothing when `CustomKernelSignerLockedEnabled` is missing. Windows would
  then write 0 there, and Microsoft's loader would refuse our driver. The value is missing in a Windows that only
  ever started with our loader. [The driver policy](research/custom-driver-signers.md) says more about it.
- **The way out:** start once with the normal entry of the boot menu, with Secure Boot on and the policy file in
  place. Windows then writes 1, and from the next start our loader passes the state. Without the policy file or with
  Secure Boot off, don't do this: Windows could write 0 for good.

## What the screen says after a refusal

The screen names the file and the reason, then gives advice that fits the reason:

- **The file was changed, or its signature is damaged:** restart and pick a snapshot, or put the
  original file back.
- **No signature, or a signer that the loader does not trust:** the file may be the original one. Then
  this Windows only starts with Secure Boot off, or from a snapshot without the file.

## The library

The cryptography is Mbed TLS 3.6.8. Our code only walks through the signature's fields and applies the
rules above. Hashes, RSA and certificate chains are the library's.

- **Why this one:** it has a certificate checker with rules we can set, and a parser for the signature
  format's building blocks. It is widely used in small devices, and it builds without an operating
  system. Its licence is Apache 2.0, which can be combined with the LGPL 3 of Quibble.
- **What is built:** 17 of its files, chosen in `system/bootloader/src/signatures/mbedtls-config.h`. No network code, no
  random numbers, no clock. The loader grows by 155 KB.
- **BearSSL** is smaller. From memory, not checked again: it does not show a certificate's issuer and
  number, and it wants a date. We would have written more of the checks ourselves.
- **The firmware's own checker** (a UEFI service for signed data) is missing on many computers.
- **Limit:** the 3.6 branch gets fixes until March 2027. The next one is 4.1, which is built differently.
  Moving to it is a job of its own.

## What is protected, and what is not

An attacker here can write to the disk while Windows is off, but has none of the keys.

| What the attacker does | Result |
| --- | --- |
| Changes the kernel, a boot driver, or our btrfs driver | Refused, Windows does not start |
| Puts an unsigned or self-signed driver in a boot driver's place | Refused |
| Adds `TESTSIGNING` or `DEBUG` to `freeldr.ini`, in any spelling | The loader ignores the option when Secure Boot is on |
| Gives a boot driver a 250-letter name in the registry | The loader cuts the name in its messages |
| Puts another program that Microsoft signed in a driver's place, such as an older version | **Accepted** |
| Changes the registry | **Accepted** |
| Puts back an older loader that our key signed | **Accepted by the firmware** |
| Changes a file that is not a program | **Accepted** |
| Changes the saved memory of a hibernated Windows | **Not checked by us** |

- **Other signed files:** the loader accepts anything that leads to Microsoft's root and may sign code.
  An old driver with a known hole still passes, and so does a driver of another Microsoft product.
  Microsoft's loader is stricter, as far as we know: it has a list of withdrawn files, and wants a
  Windows signature for the kernel. Both are possible later.
- **The registry:** it is not signed, on any Windows. An attacker can make any signed driver a boot
  driver, or turn one off. Together with the point above, this is the largest gap. Disk encryption
  closes it, not signatures.
- **Older loaders:** every loader signed before this change checks nothing. The key that signed them
  must not be the one on a real computer. Make a new key there.
- **Other files:** the loader also hands the registry, the language tables, two fonts and a few data
  files to Windows. None has a signature that the loader checks.
- **Hibernation:** Microsoft's boot manager loads a hibernated session, not our loader. The firmware
  checks that boot manager. Whether it then checks the saved memory was not looked into here.
- **After the start:** Windows checks the drivers it loads later itself. With Secure Boot on and no
  test mode, it only accepts Microsoft's signatures there.

## Speed

Measured in the lab's VM with Secure Boot on, by the loader's own count of processor time:

| Start | Programs checked | Time |
| --- | --- | --- |
| First start of a fresh copy of the VM | 129 | 262 to 505 ms, in eight runs |
| Later starts | 72 | 237 to 349 ms, in four runs |
| With one boot driver that needs a catalog | 73 | 1325 to 1544 ms, in four runs |

Almost all of the time is the hashing of about 67 MB of programs. A boot driver that needs a catalog
adds about one second, because the loader reads catalogs until it finds the right one. If such drivers
become common, the loader could remember the useful catalogs in a firmware variable.

The loader prints this time on the screen at each start. It also sends it to the serial port, where
the VM test reads it.

## Where it lives

- **`system/bootloader/src/signatures/sigcheck.cpp`:** the check itself. It makes no firmware calls, so it also runs on Linux.
- **`system/bootloader/src/signatures/sigload.cpp`:** the firmware side: is Secure Boot on, the catalogs folder, the messages.
- **The calls:** `git log --grep 'Former patch: verify-signatures'` finds the commit that calls them from Quibble.
- **Long names:** Quibble built each message in 255 bytes, without a length
  check on the names in it. A name from the registry could write past that. A message now keeps the
  first 100 bytes of each name.
- **`tests/loader-signatures/test.sh DISK`:** runs the check on Linux, on the real files of a VM's disk and
  on damaged copies.
- **`tests/loader-rules/test.sh`:** checks the rules that need no Windows disk. These are the start
  options, the signer's uses, a second signature inside the first, the build's certificate check, and
  long names. It uses the small signed programs in `tests/loader-signatures/fixtures`.
- **`tests/secure-boot/test.sh VM`:** starts a good Windows with Secure Boot on. Then one that asks for
  test mode and has a catalog driver as a boot driver. Then one with a changed byte in a boot driver,
  which must be refused.

The option `CHECKSIGNATURES` in `freeldr.ini` turns the check on without Secure Boot. It then also finds
system files that a disk fault or a bad conversion damaged. Nothing turns the check off when Secure Boot
is on.

## Not proven yet

- **A real computer:** drivers of other makers were only seen in the VM's `System32\drivers`, not loaded.
- **A second Windows after a refusal:** the loader was not tried on a snapshot right after it refused one.
- **Old drivers of other makers:** a boot driver that leads to Microsoft's old root for other companies
  is refused. The stock WinBtrfs 1.10 is one. As far as we know, Windows itself still starts them.
- **Drivers signed twice:** Windows' own `disk.sys` is one, and it passes. No other maker's driver was tried.
- **A driver from Microsoft's hardware program:** none was loaded. Its signer should lead to the 2010
  root and have the code signing use. One start with such a boot driver would show it.
- **Catalogs with SHA-1 hashes only:** the loader skips them, so a driver they list is refused.
- **Insider preview Windows:** its kernel may lead to another Microsoft root, and would then be refused.
  This comes from memory and was not checked.
- **The start options in other parts of Windows:** only the kernel's search was read. The short list
  does not depend on it.
- **Other long texts from the registry:** only the names in Quibble's messages are cut. Its reading of
  the registry has more fixed-size buffers that were not reviewed.
