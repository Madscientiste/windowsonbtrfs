# Tries the file system features Windows programs use, then Windows' own repair and install
# tools. Run it on an NTFS VM too: a check that fails there says nothing about btrfs.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$log = "$Out\results.txt"
function Check($name, [scriptblock]$test) {
    try { $r = & $test; "PASS  $name  $r" | Out-File -Append -Encoding ascii $log }
    catch { "FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" | Out-File -Append -Encoding ascii $log }
}
function Need($ok, $why) { if (-not $ok) { throw $why } }
# Runs a console program, keeps its output, and fails on a bad exit code.
function Run($file, [string[]]$arguments, [int[]]$good = @(0)) {
    $ErrorActionPreference = 'Continue'
    $text = (& $file @arguments 2>&1 | Out-String) -replace "`0", ''
    "$file $arguments`n$text`nexit $LASTEXITCODE`n" | Out-File -Append "$Out\commands.txt"
    if ($good -notcontains $LASTEXITCODE) { throw "exit $LASTEXITCODE" + ' ' + $text.Substring(0, [Math]::Min(200, $text.Length)) }
    $text
}

if (Test-Path "$job\second.txt") {
    foreach ($f in 'TelnetClient', 'Microsoft-Windows-Subsystem-Linux') {
        Check "feature $f is on after a reboot" { $s = (Get-WindowsOptionalFeature -Online -FeatureName $f).State; Need ($s -eq 'Enabled') $s }
    }
    Check 'deny rule kept after a reboot' { Need ((Get-Acl C:\lab\feat\acl.txt).AccessToString -match 'Deny') 'rule lost' }
    Check 'hidden stream kept after a reboot' { Need ((Get-Content C:\lab\feat\ads.txt -Stream note) -eq 'hidden') 'stream lost' }
    Get-WinEvent -FilterHashtable @{LogName = 'System'; Level = 1, 2 } -MaxEvents 60 -ErrorAction SilentlyContinue |
        Format-Table TimeCreated, ProviderName, Id, Message -Wrap | Out-File -Width 200 "$Out\system-errors.txt"
    return
}

$d = 'C:\lab\feat'
New-Item -ItemType Directory -Force $d | Out-Null
Set-Location $d
'hello' | Set-Content a.txt
Check 'hard link' { New-Item -ItemType HardLink h.txt -Target "$d\a.txt" | Out-Null; 'more' | Add-Content h.txt; Need ((Get-Content a.txt).Count -eq 2) 'not the same file' }
Check 'file symlink' { New-Item -ItemType SymbolicLink s.txt -Target "$d\a.txt" | Out-Null; Need ((Get-Content s.txt)[0] -eq 'hello') 'wrong content' }
Check 'folder symlink' { New-Item -ItemType SymbolicLink sd -Target C:\Windows\System32\drivers\etc | Out-Null; Need (Test-Path sd\hosts) 'not followed' }
Check 'junction' { New-Item -ItemType Junction j -Target C:\Windows\System32\drivers\etc | Out-Null; Need (Test-Path j\hosts) 'not followed' }
Check 'hidden stream' { 'x' | Set-Content ads.txt; 'hidden' | Set-Content ads.txt -Stream note; Need ((Get-Content ads.txt -Stream note) -eq 'hidden') 'wrong content' }
Check 'deny rule' {
    'x' | Set-Content acl.txt
    Run icacls @('acl.txt', '/deny', '*S-1-1-0:(W)') | Out-Null
    try { 'y' | Set-Content acl.txt } catch { return 'write refused' }
    throw 'the write went through'
}
Check 'delete a file the folder lets us delete' {
    New-Item -ItemType Directory child | Out-Null; 'x' | Set-Content child\f.txt
    Run icacls @('child\f.txt', '/inheritance:r', '/grant', '*S-1-5-18:(F)', '/deny', '*S-1-1-0:(D)') | Out-Null
    [IO.File]::Delete("$d\child\f.txt"); Need (-not (Test-Path child\f.txt)) 'still there'
}
Check 'restore a backup into a protected folder' {
    New-Item -ItemType Directory from, protected | Out-Null; 'x' | Set-Content from\f.txt
    Run icacls @('protected', '/deny', '*S-1-1-0:(WD,AD)') | Out-Null
    try { [IO.File]::WriteAllText("$d\protected\g.txt", 'x') } catch { $refused = $true }
    Need $refused 'the folder is not protected'
    Run robocopy @("$d\from", "$d\protected", '/B', '/R:0', '/W:0') @(1) | Out-Null
    Need ((Get-Content protected\f.txt) -eq 'x') 'wrong content'
}
Check 'compile C# from PowerShell' { Add-Type 'public class LabProbe { public static int Seven() { return 7; } }'; Need ([LabProbe]::Seven() -eq 7) 'wrong result' }
Check 'sparse file' {
    [IO.File]::WriteAllBytes("$d\sparse.bin", (New-Object byte[] 1))
    Run fsutil @('sparse', 'setflag', "$d\sparse.bin") | Out-Null
    $f = [IO.File]::OpenWrite("$d\sparse.bin"); $f.SetLength(5GB); $f.Seek(-1, 'End') | Out-Null; $f.WriteByte(7); $f.Close()
    Need ((Get-Item sparse.bin).Length -eq 5GB) 'wrong size'
}
Check 'path over 260 characters' {
    $p = "\\?\$d"; 1..8 | ForEach-Object { $p += '\' + ('n' * 60); [IO.Directory]::CreateDirectory($p) | Out-Null }
    [IO.File]::WriteAllText("$p\f.txt", 'deep'); Need ([IO.File]::ReadAllText("$p\f.txt") -eq 'deep') 'wrong content'
}
Check 'name with 255 characters' { $n = 'x' * 251 + '.txt'; [IO.File]::WriteAllText("\\?\$d\$n", 'x'); Need (@(Get-ChildItem $d -Filter 'xxxx*').Count -eq 1) 'not listed' }
Check 'name with 200 Japanese characters' { $n = [string][char]0x3042 * 200; [IO.File]::WriteAllText("\\?\$d\$n", 'x') }
Check 'name ignores case' { Need (Test-Path A.TXT) 'not found' }
Check 'replace a file that is open' {
    'old' | Set-Content open.txt; 'new' | Set-Content new.txt
    $f = [IO.File]::Open("$d\open.txt", 'Open', 'Read', 'ReadWrite, Delete')
    try { [IO.File]::Replace("$d\new.txt", "$d\open.txt", "$d\old.txt") } finally { $f.Close() }
    Need ((Get-Content open.txt) -eq 'new') 'wrong content'
}
Check 'lock part of a file' {
    $f = [IO.File]::Open("$d\a.txt", 'Open', 'ReadWrite', 'ReadWrite'); $g = [IO.File]::Open("$d\a.txt", 'Open', 'ReadWrite', 'ReadWrite')
    try { $f.Lock(0, 2); try { $g.Lock(0, 2) } catch { return 'second lock refused' }; throw 'both got the lock' } finally { $f.Close(); $g.Close() }
}
Check 'memory-mapped write' {
    $m = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateFromFile("$d\map.bin", 'Create', [NullString]::Value, 64MB)
    $v = $m.CreateViewAccessor(); for ($i = 0; $i -lt 64MB; $i += 1MB) { $v.Write([long]$i, [int]$i) }; $v.Flush(); $v.Dispose(); $m.Dispose()
    $b = [IO.File]::ReadAllBytes("$d\map.bin"); for ($i = 0; $i -lt 64MB; $i += 1MB) { Need ([BitConverter]::ToInt32($b, $i) -eq $i) "wrong at $i" }
}
Check 'folder change notice' {
    $w = New-Object IO.FileSystemWatcher $d; Register-ObjectEvent $w Created -SourceIdentifier made; $w.EnableRaisingEvents = $true
    'x' | Set-Content noticed.txt; Need (Wait-Event made -Timeout 10) 'no notice'
}
Check 'file transaction (used to install Windows parts)' {
    Run fsutil @('transaction', 'list') | Out-Null
    Add-Type -Namespace Lab -Name Tx -MemberDefinition '
        [DllImport("ktmw32.dll", SetLastError=true)] public static extern IntPtr CreateTransaction(IntPtr a, IntPtr b, int c, int d, int e, int f, string g);
        [DllImport("ktmw32.dll", SetLastError=true)] public static extern bool CommitTransaction(IntPtr t);
        [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern bool DeleteFileTransacted(string p, IntPtr t);'
    'x' | Set-Content tx.txt
    $t = [Lab.Tx]::CreateTransaction(0, 0, 0, 0, 0, 0, 'lab')
    $ok = [Lab.Tx]::DeleteFileTransacted("$d\tx.txt", $t); $e = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
    Need $ok "error $e"
    Need ([Lab.Tx]::CommitTransaction($t) -and -not (Test-Path tx.txt)) 'not deleted'
}
Check 'timestamps' { $t = Get-Date '2001-02-03 04:05:06'; (Get-Item a.txt).CreationTime = $t; (Get-Item a.txt).LastWriteTime = $t; Need ((Get-Item a.txt).CreationTime -eq $t -and (Get-Item a.txt).LastWriteTime -eq $t) 'changed' }
Check 'change journal (search and backup tools)' { Run fsutil @('usn', 'queryjournal', 'C:') | Out-Null }
Check 'shadow copy (restore points, backups)' { $r = ([wmiclass]'root\cimv2:Win32_ShadowCopy').Create('C:\', 'ClientAccessible'); Need ($r.ReturnValue -eq 0) "code $($r.ReturnValue)" }
Check 'NTFS compression' { Run compact @('/c', 'a.txt') | Out-Null; Need ((Get-Item a.txt).Attributes -match 'Compressed') 'not compressed' }
Check 'file encryption (EFS)' { 'x' | Set-Content efs.txt; [IO.File]::Encrypt("$d\efs.txt"); Need ((Get-Item efs.txt).Attributes -match 'Encrypted') 'not encrypted' }
Check 'resize the partition (query)' { $s = Get-PartitionSupportedSize -DriveLetter C -ErrorAction Stop; "min $([int]($s.SizeMin / 1GB)) GB" }
Check 'antivirus is on' { $s = Get-MpComputerStatus; Need $s.RealTimeProtectionEnabled 'off' }
# A package that failed its check at install is flagged, and Windows may start an older program in its place.
Check 'Store apps start and are not flagged (Notepad, Calculator, winget)' {
    foreach ($name in 'Microsoft.WindowsNotepad', 'Microsoft.WindowsCalculator', 'Microsoft.DesktopAppInstaller') {
        $p = Get-AppxPackage $name
        Need ($p -and "$($p.Status)" -eq 'Ok') "$name is $(if ($p) { $p.Status } else { 'missing' })"
    }
    Start-Process notepad; Start-Process calc; Start-Sleep 15
    Need (Get-Process notepad -ErrorAction SilentlyContinue) 'Notepad is not running'
    Need (Get-Process CalculatorApp -ErrorAction SilentlyContinue) 'Calculator is not running'
    Stop-Process -Name notepad, CalculatorApp -Force
    $v = Run "$env:LOCALAPPDATA\Microsoft\WindowsApps\winget.exe" @('--version')
    Need ("$v" -match 'v\d') "winget said $v"
    "$v".Trim()
}
Check 'install a Store app (Notepad again)' { $p = Get-AppxPackage Microsoft.WindowsNotepad; Add-AppxPackage -ForceApplicationShutdown -DisableDevelopmentMode -Register "$($p.InstallLocation)\AppxManifest.xml" -ErrorAction Stop }
Check 'sector sizes' { $t = Run fsutil @('fsinfo', 'sectorinfo', 'C:'); Need ("$t" -match 'LogicalBytesPerSector\s*:\s*512\b') $t }
Check 'Settings starts' { Start-Process ms-settings:about; Start-Sleep 15; Need (Get-Process SystemSettings -ErrorAction SilentlyContinue) 'not running'; Stop-Process -Name SystemSettings -Force }
Check 'chkdsk' { Run chkdsk @('C:') | Out-Null }
Check 'system file scan (sfc)' {
    # It prints hundreds of progress lines first, so keep only what it says at the end.
    $t = (Run sfc @('/verifyonly') @(0, 1)) -replace '(?s).*100% complete\.', '' -replace '(?s)Beginning system scan.*some time\.', ''
    Need ($t -match 'did not find any') $t
}
Check 'enable a feature (Telnet)' { Run dism @('/online', '/english', '/enable-feature', '/featurename:TelnetClient', '/norestart') @(0, 3010) | Out-Null }
Check 'enable a feature that needs a reboot (WSL)' { Run dism @('/online', '/english', '/enable-feature', '/featurename:Microsoft-Windows-Subsystem-Linux', '/norestart') @(0, 3010) | Out-Null }
Check 'component store scan (DISM)' { $t = Run dism @('/online', '/english', '/cleanup-image', '/scanhealth'); Need ($t -match 'No component store corruption') $t }
Set-Location C:\
New-Item "$job\second.txt" | Out-Null
New-Item "$job\reboot" | Out-Null
