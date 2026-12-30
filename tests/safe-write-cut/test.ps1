# Three programs overwrite parts of their own file until the power goes. No part that Windows had called safe may be lost.
Add-Type -Path "$PSScriptRoot\SafeWrites.cs"
[SafeWrites]::Folder = $Dir

function Change {
    if ($Round -eq 0) {
        [SafeWrites]::Make()
        Start-Sleep 35 # the files have to be in a full save, or the driver can't use its log for them
    }
    [SafeWrites]::Write()
}

function Check { [SafeWrites]::Check([SafeWrites]::Ranges((Get-Safe))) }
