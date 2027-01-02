# Two starts: one that updates the boot loader, and one with the new loader.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = $PSScriptRoot
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Check($what, $ok) { if ($ok) { Say "ok: $what" } else { Say "FAIL: $what" } }
mountvol S: /S
$boot = 'S:\EFI\WindowsOnBtrfs'
function Hash($name) { (Get-FileHash "$boot\$name").Hash }
$fallback = '..\Boot\bootx64.efi'
function Updater { & "$job\wob-update.exe" check | Select-Object -Last 1 | ForEach-Object { Say "  wob-update check -> $(($_ | ConvertFrom-Json).event)" } }
Check 'Secure Boot is on' (Confirm-SecureBootUEFI)
$state = 'HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State'

if (!(Test-Path "$job\before.txt")) {
    Hash 'loader.efi' | Set-Content "$job\before.txt"
    # A loader from before version 0.2.0 doesn't tell Windows that Secure Boot is on. The updater has to see it anyway.
    if (Test-Path $state) { Remove-Item -Recurse $state }
    Check 'Windows does not know that Secure Boot is on' (!(Test-Path $state))
    Remove-Item "$boot\boot.log", "$boot\loader-old.efi" -ErrorAction SilentlyContinue
    $env:LOADER = "$env:TEMP\new"
    New-Item -ItemType Directory $env:LOADER | Out-Null
    Copy-Item "$job\loader.efi", "$job\btrfs.efi" $env:LOADER
    $ErrorActionPreference = 'Continue'
    $said = & "$job\loader-test.exe" --ignored --nocapture takes_the_key 2>&1 | Out-String
    $done = $LASTEXITCODE -eq 0 -and $said -match '1 passed'
    $ErrorActionPreference = 'Stop'
    if (!$done) { Say $said }
    Check 'the updater reads SecureBoot = 1 from the firmware' ($said -match 'SecureBoot = Some\(\[1\]\)')
    Check 'no key: nothing changes. With the key: the loader is signed and in place' $done
    Check 'the loader from before is the spare' ((Hash 'loader-old.efi') -eq (Get-Content "$job\before.txt"))
    Updater
    Check 'the fallback waits until the new loader has started Windows' ((Hash $fallback) -eq (Get-Content "$job\before.txt"))
    Check 'the empty log is there' ((Get-Item "$boot\boot.log").Length -eq 131072)
    Check 'nothing is left over' (!(Get-ChildItem $boot -Recurse -Filter *.new))
    $key = Get-ChildItem Cert:\LocalMachine\My | Where-Object Subject -Like '*Database Key*'
    Check 'Windows has one key, not the one that the firmware does not trust' (@($key).Count -eq 1)
    $rsa = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($key)
    $who = (Get-Acl "$env:ProgramData\Microsoft\Crypto\Keys\$($rsa.Key.UniqueName)").Access.IdentityReference.Value | Sort-Object -Unique
    Say "who can read the key: $($who -join ', ')"
    Check 'only administrators and Windows can' (!($who | Where-Object { $_ -notin 'BUILTIN\Administrators', 'NT AUTHORITY\SYSTEM' }))
    Check 'the key does not come out again' ($rsa.Key.ExportPolicy -eq 'None')
    Say 'first done'
    if ($done) { New-Item -ItemType File "$job\reboot" | Out-Null }
    return
}
$log = [IO.File]::ReadAllText("$boot\boot.log")
Say (($log -split "`n" | Where-Object { $_ -match '^(loader|secure boot): |handed over' }) -join '; ')
Check 'Windows started with the new loader' ($log.Contains("loader: $((Get-Content "$job\version.txt").Trim())") -and $log.Contains('handed over to Windows'))
Check 'Windows knows now that Secure Boot is on' ((Get-ItemProperty $state).UEFISecureBootEnabled -eq 1)
Copy-Item 'S:\EFI\Microsoft\Boot\bootmgfw.efi' "$boot\$fallback"
Updater
Check "Microsoft's loader stays" ((Hash $fallback) -eq (Hash '..\Microsoft\Boot\bootmgfw.efi'))
# The same loader without its signature, so the test also works in a VM with a loader from before version 0.2.0.
Copy-Item "$job\loader.efi" "$boot\$fallback"
Updater
Check 'another fallback of ours is the new loader now' ((Hash $fallback) -eq (Hash 'loader.efi'))
Check 'and it has the new btrfs reader' ((Hash '..\Boot\drivers\btrfs.efi') -eq (Hash 'drivers\btrfs.efi'))
Check 'no half copy is left over' (!(Get-ChildItem S:\EFI -Recurse -Filter *.new))
Say 'second done'
