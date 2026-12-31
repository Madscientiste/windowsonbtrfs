# Runs checks.ps1, which prepare.sh makes. Run it on an NTFS VM too: a check that fails there is wrong itself.
function Need($ok, $why) { if (-not $ok) { throw $why } }
function Run($file, [string[]]$arguments) {
    $ErrorActionPreference = 'Continue'
    $text = & $file @arguments 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "exit $LASTEXITCODE $text" }
    $text
}

function Change {
    $d = $Dir
    Set-Location $d
    # PowerShell is not on the list. Its own stack holds no listed file, so it must hear the true name.
    Must 'other programs get the true name' {
        $name = [IO.DriveInfo]::new('C').DriveFormat
        $driver = (Get-CimInstance Win32_SystemDriver -Filter "Name='btrfs'").State
        $true_name = if ($driver -eq 'Running') { 'Btrfs' } else { 'NTFS' }
        Need ($name -eq $true_name) "PowerShell hears $name"
    }
    . "$PSScriptRoot\checks.ps1"
}
