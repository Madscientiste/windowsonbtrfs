# Use the driver with Secure Boot on

Secure Boot only lets signed programs start, and Microsoft's boot loader refuses a driver that Microsoft did not sign.
My driver has no signature from Microsoft. This page shows how to make your own Windows accept it, with keys that only
you have.

**How it works:** the owner of a computer can give it their own Secure Boot keys. Since the update of April 2026,
Windows 11 also reads a **policy file** that is signed with the first of those keys. It is a list of certificates that
may sign drivers. Microsoft calls this [custom kernel
signers](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/design/custom-kernel-signers).
It needs version 24H2 or later, and any edition except Home.

**The policy file is not in this repository.** It is made from an example that belongs to Microsoft and is already
inside your Windows. So you make your own, in a few minutes.

## Before you start

- **Find your BitLocker recovery key first.** BitLocker is the disk encryption of Windows, and many computers have it on
  without asking. After a change of the Secure Boot keys, or when Secure Boot goes on or off, another Windows on this
  computer can ask for that key. Without it, the files of that Windows are lost. Check it for each Windows: this
  shows the key, as administrator: `manage-bde -protectors -get C:`. Write it down on paper, or keep it on another device.
- **Your Linux must be signed too.** With Secure Boot on, a Linux whose boot loader is not signed no longer starts.
- **I tried this in virtual machines,** also with memory integrity on. On my laptop, Secure Boot is on too, but Windows
  starts there through my own loader, without this policy.
- **It counts for every Windows on the computer.** The firmware remembers the policy. As long as Secure Boot is on,
  another Windows also refuses drivers that neither Microsoft nor you signed.
- **Don't delete the policy file while Secure Boot is on.** In my tests, another Windows on the same computer no longer
  started then. The way out was to turn Secure Boot off and start that Windows once.
- **You need** Linux with `openssl`, `osslsigncode`, `xxd`, `python3` and `mtools`, and any Windows 11 for step 3. The
  builds also need [the tools of the usage guide](../../../docs/guide.md#install).

## 1. Make your keys

There are three: the platform key (PK), the key exchange key (KEK), and the key for programs (db). Do you already have
your own? Then use those, and change the file names in the commands below. For example, `sbctl` calls them `PK/PK.key`
and `PK/PK.pem`. I have not tried keys that `sbctl` made.

```sh
mkdir -p keys
for name in PK KEK db; do
    [ -f "keys/$name.key" ] || openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 3650 -subj "/CN=My computer $name" \
        -keyout "keys/$name.key" -out "keys/$name.crt"
done
```

**Keep the `.key` files secret, and make a copy.** Git ignores the folder `keys`, so they are never in a commit. Whoever has them can start any program on your computer.

The firmware must trust the three `.crt` files. How to add them differs for each computer. Keep Microsoft's own
certificates in the list too, because Microsoft's loader and many graphics cards need them.

## 2. Build and sign the boot loader

```sh
cargo wob build driver
cargo wob build bootloader
mkdir -p wob/loader
rm -f wob/loader/*.efi
for name in quibble btrfs; do
    osslsigncode sign -h sha256 -certs keys/db.crt -key keys/db.key -in ".lab/bootloader/$name.efi" -out "wob/loader/$name.efi"
done
```

The first build of the driver also makes the certificate that signs it, in `.lab/cache/test-signing`. **Keep `key.pem`
in that folder secret, and make a copy.** Your Windows will trust every driver signed with it. Later builds use the
same key, so the policy stays right after an update of the driver.

## 3. Make the first half of the policy, in Windows

Copy [`template.ps1`](template.ps1) to a Windows 11, and run this as administrator:

```powershell
powershell -ExecutionPolicy Bypass -File template.ps1 -Out C:\policy
```

It changes nothing in that Windows. It takes Microsoft's example and makes four changes:

- **The policy is signed,** so the option for policies without a signature goes (option 6).
- **It only covers drivers,** not your programs (option 0 goes).
- **No other file can add to it** (option 17 goes).
- **Two more certificates count:** the one that signs the driver, and the one that signs the policy itself. Their
  places are still empty.

The result is `C:\policy\template.bin`. Copy it to your Linux. Don't share it, nor the `policy.xml` beside it, because
most of both is Microsoft's.

With the test lab, one command does this step in a virtual machine: `tools/lab/policy-template.sh win11`. It writes
`.lab/cache/policy/template.bin`.

## 4. Make the second half, in Linux

[`make.sh`](make.sh) fills in the two certificates and signs the file with your platform key:

```sh
system/driver/policy/make.sh template.bin .lab/cache/test-signing/cert.pem keys/PK.key keys/PK.crt wob/policy
```

## 5. Install

1. Get Windows 11 from Microsoft, and build the stick:

   ```sh
   tools/lab/fetch-windows.sh 11
   cargo wob build installer
   ```

2. Put the folder `wob` on the USB stick. On a Ventoy stick, copy it to the top of the big partition. For the stick's
   own image, run `mcopy -o -s -i .lab/installer/stick.img@@1M wob ::/` before you write it.
3. Turn Secure Boot **off**, and [install Windows](../../../apps/installer/README.md).
4. When the installer is done, turn Secure Boot **on**, before Windows starts for the first time.

**That first start decides.** Windows then writes in its registry whether it accepts such a policy. The value is
`CustomKernelSignerLockedEnabled`, under `HKLM\SYSTEM\CurrentControlSet\Control\CI\Protected`: 1 is yes, and 0 is no.
When the policy is missing at that moment, or Secure Boot is off, Windows refuses it from then on.

## When it doesn't work

- **Error `0xc0000428` with `btrfs.sys`:** Windows refused the driver, so it did not accept the policy. "Backup start"
  in the boot menu still starts Windows.
- **The other Windows doesn't start any more:** turn Secure Boot off and start it once. The firmware then
  forgets the policy. If it asks for a BitLocker recovery key, that is the key from the top of this page.
- **Windows sees an empty policy:** the signature must have format version 1, and `openssl` writes version 3. `make.sh`
  repairs that, so use it instead of signing by hand.

**Not tested:** this policy on a real computer, a new version of a policy that Windows already accepted, a policy signed
with the KEK instead of the PK, and drivers of other makers under it.
