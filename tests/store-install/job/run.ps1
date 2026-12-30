# Installs a Store package from its file, then looks at what Windows' check left on it. test.sh runs this twice.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
function Say($text) { $port = New-Object System.IO.Ports.SerialPort COM1, 115200; $port.Open(); $port.Write("`n$text`n"); $port.Close() }
function Check($name, [scriptblock]$test) {
    try { & $test | Out-Null; Say "STORE PASS  $name" }
    catch { Say "STORE FAIL  $name  $(("$_" -replace '\s+', ' ').Trim())" }
}
function Need($ok, $why) { if (-not $ok) { throw $why } }
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Label {
    [DllImport("advapi32", CharSet = CharSet.Unicode)] static extern uint GetNamedSecurityInfoW(string name, int type, uint info,
        IntPtr owner, IntPtr group, IntPtr dacl, IntPtr sacl, out IntPtr sd);
    [DllImport("advapi32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool ConvertSecurityDescriptorToStringSecurityDescriptorW(
        IntPtr sd, uint revision, uint info, out IntPtr text, out uint length);
    // PROCESS_TRUST_LABEL_SECURITY_INFORMATION
    public static string Of(string path) {
        IntPtr sd, text; uint length;
        if (GetNamedSecurityInfoW(path, 1, 0x80, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out sd) != 0) return "";
        return ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, 1, 0x80, out text, out length) ? Marshal.PtrToStringUni(text) : "";
    }
}
'@
function Marks($path) { (fsutil file queryEA $path 2>&1 | Select-String 'Ea Name: (.*)' | ForEach-Object { $_.Matches[0].Groups[1].Value.Trim() }) -join ' ' }

$id = 'Microsoft.WindowsTerminalPreview'
# The label that the app service gives each file of a package that passed its check.
$label = 'S-1-19-512-4096'

if (Test-Path "$job\check.txt") {
    $p = Get-AppxPackage $id
    Check 'the package is still there after a restart' { Need $p 'missing' }
    Check 'it is not flagged as changed after a restart' { Need ($p -and "$($p.Status)" -notmatch 'Modified|Tampered|NeedsRemediation') "$($p.Status)" }
    Check 'its program keeps the mark of the check' { Need ((Marks "$($p.InstallLocation)\WindowsTerminal.exe") -match 'APPXFICACHE') 'no mark' }
    # Its frameworks are other packages. A VM that was installed with an older driver has them flagged.
    if ("$($p.Status)" -ne 'Ok') { Say "STORE NOTE  the app was not started: status $($p.Status)"; Say 'STORE done'; return }
    # Windows shows this program's own view of AppData through the filter bindflt, which must accept C:.
    Check 'the app starts' {
        Start-Process "shell:AppsFolder\$($p.PackageFamilyName)!App"
        $end = (Get-Date).AddSeconds(60)
        while (-not (Get-Process WindowsTerminal -ErrorAction SilentlyContinue | Where-Object MainWindowHandle)) {
            Need ((Get-Date) -lt $end) 'no window after 60 seconds'
            Start-Sleep 1
        }
    }
    Say 'STORE done'
    return
}

$since = Get-Date
Check 'the package installs' { Add-AppxPackage -Path "$job\package.msixbundle" }
$p = Get-AppxPackage $id
$exe = "$($p.InstallLocation)\WindowsTerminal.exe"
Check 'Windows checked every file and labelled the package' {
    $events = Get-WinEvent -LogName Microsoft-Windows-AppXDeploymentServer/Operational | Where-Object { $_.TimeCreated -ge $since }
    Need ($events | Where-Object { $_.Id -eq 8101 }) 'no event 8101 (check finished)'
    Need (-not ($events | Where-Object { $_.Id -eq 8104 })) 'event 8104 (check failed)'
    Need ([Label]::Of($exe) -match $label) 'no trust label'
}
Check 'its program has the mark of the check' { Need ((Marks $exe) -match 'APPXFICACHE') "marks: $(Marks $exe)" }
Say "STORE NOTE  status $($p.Status)"
Say 'STORE done'
