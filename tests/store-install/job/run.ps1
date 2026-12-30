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

# Windows gives such an app its own view of AppData through the filter bindflt, which must accept C:.
function Try-OwnAppData {
    $dir = 'C:\lab\own-appdata'
    New-Item -ItemType Directory -Force $dir | Out-Null
    Add-Type -OutputType WindowsApplication -OutputAssembly "$dir\app.exe" -TypeDefinition @'
using System; using System.IO;
static class App { static void Main() {
    File.WriteAllText(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "wob-own.txt"), "x"); } }
'@
    Add-Type -AssemblyName System.Drawing
    (New-Object Drawing.Bitmap 44, 44).Save("$dir\logo.png")
    Copy-Item "$job\AppxManifest.xml" $dir
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
    New-Item $key -Force | Out-Null
    Set-ItemProperty $key AllowDevelopmentWithoutDevLicense 1 -Type DWord # or Windows refuses a package without a signature
    Add-AppxPackage -Register "$dir\AppxManifest.xml"
    $family = (Get-AppxPackage WobOwnAppData).PackageFamilyName
    Start-Process explorer.exe "shell:AppsFolder\$family!App"
    $end = (Get-Date).AddSeconds(30)
    while (-not (Test-Path "$env:LOCALAPPDATA\Packages\$family\LocalCache\Local\wob-own.txt")) {
        Need (-not (Test-Path "$env:LOCALAPPDATA\wob-own.txt")) 'its file is in the AppData of everybody'
        Need ((Get-Date) -lt $end) 'it wrote nothing in 30 seconds, so it did not start'
        Start-Sleep 1
    }
}

$id = 'Microsoft.WindowsTerminalPreview'
# The label that the app service gives each file of a package that passed its check.
$label = 'S-1-19-512-4096'

if (Test-Path "$job\check.txt") {
    $p = Get-AppxPackage $id
    Check 'the package is still there after a restart' { Need $p 'missing' }
    Check 'it is not flagged as changed after a restart' { Need ($p -and "$($p.Status)" -notmatch 'Modified|Tampered|NeedsRemediation') "$($p.Status)" }
    Check 'its program keeps the mark of the check' { Need ((Marks "$($p.InstallLocation)\WindowsTerminal.exe") -match 'APPXFICACHE') 'no mark' }
    Check 'a packaged app gets its own AppData' { Try-OwnAppData }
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
# Its frameworks are other packages. A VM that was installed with an older driver has them flagged.
Say "STORE NOTE  status $($p.Status)"
Say 'STORE done'
