# A normal Windows user, in the group Users only, sends the requests that a review proved dangerous. Each must be refused,
# or answered without harm, and Windows must still run at the end. Some of them write to a kernel address.
$mappings = 'HKLM:\SYSTEM\CurrentControlSet\Services\btrfs\Mappings'
# Developer Mode lets anybody make a symbolic link, as on NTFS.
$developer = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
$said = New-Object Collections.Generic.List[string]

# Windows can stop in any step, so the host hears each answer right after its step.
function Say($line) { $said.Add($line); Note $line }
function Hear {
    $file = "$Dir\results\said.txt"
    if (Test-Path $file) { Get-Content $file | ForEach-Object { Say $_ }; Remove-Item $file }
}
function Admin($step) { & "$Dir\as-user.ps1" $step; Hear }

function Change {
    $password = ConvertTo-SecureString 'Lab-only-1' -AsPlainText -Force
    New-LocalUser stranger -Password $password | Out-Null
    Add-LocalGroupMember -SID S-1-5-32-545 -Member stranger
    New-Item -ItemType Directory -Force C:\lab\driver-requests\results | Out-Null
    icacls C:\lab\driver-requests\results /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    Copy-Item "$PSScriptRoot\as-user.ps1" C:\lab\driver-requests\as-user.ps1
    function Step($step) {
        Note "step $step"
        Start-Process powershell.exe -Credential (New-Object PSCredential 'stranger', $password) -WorkingDirectory C:\ -Wait `
            -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File C:\lab\driver-requests\as-user.ps1 $step"
        Hear
    }
    function Writable($when) {
        try {
            Write-VolumeCache C
            [IO.File]::WriteAllText("C:\lab\driver-requests\probe-$when.txt", 'x')
            Say "disk after $when writable"
        } catch { Say "disk after $when NOT writable: $($_.Exception.Message)" }
    }
    # The steps that only answer come first. The last ones crashed Windows before the fixes, so they go one by one.
    Step safe
    # For the second review: a private Linux folder, a sticky one, and a file of uid 0 that keeps its Windows permissions.
    New-Item -ItemType Directory -Force C:\lab\driver-requests\home, C:\lab\driver-requests\tmp | Out-Null
    Set-Content C:\lab\driver-requests\home\notes.txt 'private notes'
    Set-Content C:\lab\driver-requests\tmp\other.txt 'anybody may write'
    Set-Content C:\lab\driver-requests\results\root-owned.txt 'root'
    Admin admin
    Step review2
    # For the third review: files that a user may only read, and ada, whose Linux user 1000 has a file anybody may write.
    New-Item -ItemType Directory -Force C:\lab\driver-requests\ow | Out-Null
    foreach ($n in 'readable1', 'readable2', 'readable3', 'readable4') {
        $f = "C:\lab\driver-requests\ow\$n.txt"
        Set-Content $f "text of $n"
        $acl = New-Object Security.AccessControl.FileSecurity
        $acl.SetAccessRuleProtection($true, $false)
        foreach ($sid in 'S-1-5-32-544', 'S-1-5-18') { $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier $sid), 'FullControl', 'Allow'))) }
        $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier 'S-1-5-32-545'), 'ReadAndExecute', 'Allow')))
        [IO.File]::SetAccessControl($f, $acl)
    }
    Set-Content C:\lab\driver-requests\ow\readable4.txt -Stream s 'text of the stream'
    New-LocalUser ada -Password $password | Out-Null
    Add-LocalGroupMember -SID S-1-5-32-545 -Member ada
    New-Item -Path $mappings -Force | Out-Null
    New-ItemProperty -Path $mappings -Name (Get-LocalUser ada).SID.Value -Value 1000 -PropertyType DWord -Force | Out-Null
    Start-Sleep -Seconds 5
    New-Item -ItemType Directory -Force C:\lab\driver-requests\home2 | Out-Null
    Set-Content C:\lab\driver-requests\home2\shared.txt 'shared by ada'
    Admin admin3
    Step review3
    $sizes = Get-ChildItem C:\lab\driver-requests\ow | ForEach-Object { "$($_.Name) $($_.Length)" }
    Say "review3 sizes $($sizes -join ', '), stream $((Get-Item C:\lab\driver-requests\ow\readable4.txt -Stream s).Length)"
    Step mknod
    Start-Sleep -Seconds 40
    Writable 'mknod'
    # For the fourth review, without Developer Mode. Each of these set C: read-only before its fix, so a check follows each.
    Admin admin4
    foreach ($step in 'subvol', 'reparse', 'ea', 'sd', 'stream', 'legacy', 'races') {
        Step "review4-$step"
        Writable $step
    }
    if (-not (Test-Path $developer)) { New-Item $developer | Out-Null }
    New-ItemProperty -Force $developer AllowDevelopmentWithoutDevLicense -Value 1 -PropertyType DWord | Out-Null
    Step developer
    foreach ($step in 'control', 'volume', 'ranges', 'retrieval', 'zero', 'csum') { Step $step }
    Writable 'all'
    # This one stopped Windows before the fix, so it comes last.
    Step usage
    Say 'still runs'
    $wanted = (Get-Content "$PSScriptRoot\expected.txt") -replace '^WINDOWS ', ''
    $different = Compare-Object $wanted $said -CaseSensitive
    foreach ($line in $different) {
        $what = if ($line.SideIndicator -eq '<=') { 'expected' } else { 'happened' }
        Fail "${what}: $($line.InputObject)"
    }
    if (-not $different) { Pass "all $($wanted.Count) answers are as expected" }
}

function Clean {
    foreach ($user in 'stranger', 'ada') {
        $id = (Get-LocalUser $user -ErrorAction SilentlyContinue).SID
        if (-not $id) { continue }
        Get-CimInstance Win32_UserProfile -Filter "SID='$id'" | Remove-CimInstance
        Remove-LocalUser $user
    }
    Remove-Item $mappings -Recurse -ErrorAction SilentlyContinue
    Remove-ItemProperty $developer AllowDevelopmentWithoutDevLicense -ErrorAction SilentlyContinue
}
