# Runs in a Windows with Secure Boot on. The first start reports the boot options, then does two things an
# attacker with admin rights could do, and restarts. The second start reports the boot options again.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$options = (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control).SystemStartOptions
if (Test-Path "$job\second") {
    "second: $options" | Out-File -Append "$Out\options.txt"
    return
}
"first: $options" | Out-File "$Out\options.txt"

# Only a catalog vouches for this driver. As a boot driver, it makes the loader search the catalogs.
Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\wmiacpi Start 0 -Type DWord

# Test mode lets Windows load drivers that anyone signed. The loader has to ignore it, also in the second
# form: Windows looks for the word anywhere in its options.
mountvol S: /S
foreach ($ini in 'S:\EFI\Boot\freeldr.ini', 'S:\EFI\Microsoft\Boot\freeldr.ini') {
    $lines = Get-Content $ini | Where-Object { $_ -notmatch '^Options=' }
    $lines -replace '^(SystemPath=.*)$', "`$1`r`nOptions=/TESTSIGNING /X=TESTSIGNING" | Set-Content $ini
}
mountvol S: /D
New-Item -ItemType File "$job\second", "$job\reboot" | Out-Null
