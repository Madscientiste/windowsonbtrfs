# Runs in a Windows with Secure Boot on. The first start reports the boot options, then does two things an
# attacker with admin rights could do, and restarts. The second start reports the boot options again, and what
# Windows says about Secure Boot. The third start does the same, with Secure Boot off.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$options = (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions
if (Test-Path "$job\second") {
    $start = if (Test-Path "$job\third") { 'third' } else { 'second' }
    Add-Type -Namespace Lab -Name Nt -MemberDefinition '[DllImport("ntdll.dll")] public static extern int NtQuerySystemInformation(int what, byte[] data, int size, out int got);'
    $data = New-Object byte[] 2
    $got = 0
    $status = [Lab.Nt]::NtQuerySystemInformation(145, $data, 2, [ref]$got) # SystemSecureBootInformation
    $state = (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State -ErrorAction SilentlyContinue).UEFISecureBootEnabled
    "${start}: $options" | Out-File -Append "$Out\options.txt"
    "$start state: firmware=$(Confirm-SecureBootUEFI) registry=$state status=$status enabled=$($data[0]) capable=$($data[1])" |
        Out-File -Append "$Out\options.txt"
    New-Item -ItemType File -Force "$job\third" | Out-Null
    return
}
"first: $options" | Out-File "$Out\options.txt"

# Only a catalog vouches for this driver. As a boot driver, it makes the loader search the catalogs.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\wmiacpi Start 0 -Type DWord

# Test mode lets Windows load drivers that anyone signed. The loader has to ignore it, also in the second
# form: Windows looks for the word anywhere in its options.
mountvol S: /S
foreach ($ini in (Get-ChildItem S:\EFI -Recurse -Filter freeldr.ini).FullName) {
    $lines = Get-Content $ini | Where-Object { $_ -notmatch '^Options=' }
    $lines -replace '^(SystemPath=.*)$', "`$1`r`nOptions=/TESTSIGNING /X=TESTSIGNING" | Set-Content $ini
}
mountvol S: /D
New-Item -ItemType File "$job\second", "$job\reboot" | Out-Null
