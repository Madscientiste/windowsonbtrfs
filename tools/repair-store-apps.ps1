# Repairs the Store packages that a driver before December 30, 2026 flagged "Modified, NeedsRemediation".
# Run it once as an administrator, after the driver update and a restart:
#   powershell -ExecutionPolicy Bypass -File repair-store-apps.ps1
# Windows could not check these packages then, but their files did not change. This checks each file against the
# hashes that the package lists in AppxBlockMap.xml, and clears the flag only when all of them match.
# A package with a changed file keeps its flag. Then the Store updates every app it can, which also replaces those.
#Requires -RunAsAdministrator
$ErrorActionPreference = 'Stop'
[Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime] | Out-Null
$manager = New-Object Windows.Management.Deployment.PackageManager
$sha = [Security.Cryptography.SHA256]::Create()

function Test-Package($dir) {
    if (-not $dir -or -not (Test-Path -LiteralPath "$dir\AppxBlockMap.xml")) { return 'no files to check' }
    $map = New-Object Xml.XmlDocument
    $map.Load("$dir\AppxBlockMap.xml")
    $files = @($map.BlockMap.File | Where-Object { $_ })
    if (-not $files) { return 'its list of hashes is empty' }
    foreach ($file in $files) {
        $path = Join-Path $dir $file.Name
        if (-not (Test-Path -LiteralPath $path)) { return "$($file.Name) is missing" }
        $data = [IO.File]::ReadAllBytes($path)
        if ($data.Length -ne [long]$file.Size) { return "$($file.Name) has another size" }
        $i = 0
        foreach ($block in @($file.Block | Where-Object { $_ })) {
            $length = [Math]::Min(65536, $data.Length - $i * 65536)
            if ([Convert]::ToBase64String($sha.ComputeHash($data, $i * 65536, $length)) -ne $block.Hash) { return "$($file.Name) changed" }
            $i++
        }
    }
}

# Frameworks first: the apps that use them depend on their state.
$flagged = @(Get-AppxPackage -AllUsers | Where-Object { "$($_.Status)" -match 'Modified|NeedsRemediation|Tampered' } |
    Sort-Object { -not $_.IsFramework })
$kept = 0
foreach ($package in $flagged) {
    # Windows sets these for reasons that have nothing to do with the driver.
    if ("$($package.Status)" -match 'Tampered|Disabled|LicenseIssue') { $problem = "it is $($package.Status)" }
    else { try { $problem = Test-Package $package.InstallLocation } catch { $problem = $_.Exception.Message } }
    if ($problem) {
        Write-Host "kept   $($package.Name): $problem"
        $kept++
        continue
    }
    try {
        $manager.ClearPackageStatus($package.PackageFullName, [Windows.Management.Deployment.PackageStatus]::Modified)
        Write-Host "repaired $($package.Name)"
    } catch {
        Write-Host "kept   $($package.Name): $($_.Exception.Message)"
        $kept++
    }
}
$left = @(Get-AppxPackage -AllUsers | Where-Object { "$($_.Status)" -ne 'Ok' })
Write-Host "$($flagged.Count - $kept) of $($flagged.Count) repaired. Not Ok now: $($left.Count)"

# With the frameworks Ok again, Store updates install. Each update is checked again, and gets the marks the
# driver now keeps. This needs the internet; it stops when nothing changed for 10 minutes, or after 45.
$before = @{}
Get-AppxPackage -AllUsers | ForEach-Object { $before[$_.PackageFullName] = $true }
Write-Host 'Asking the Store for updates...'
$scan = Get-CimInstance -Namespace root\cimv2\mdm\dmmap -ClassName MDM_EnterpriseModernAppManagement_AppManagement01 |
    Invoke-CimMethod -MethodName UpdateScanMethod
if ($scan.ReturnValue -ne 0) { throw "The Store refused to look for updates (code $($scan.ReturnValue)). Run this again later." }
$last = ''; $quiet = 0
for ($minute = 1; $minute -le 45 -and $quiet -lt 10; $minute++) {
    Start-Sleep 60
    $now = (Get-AppxPackage -AllUsers | ForEach-Object PackageFullName | Sort-Object) -join ','
    if ($now -eq $last) { $quiet++ } else { $quiet = 0 }
    $last = $now
}
$new = @(Get-AppxPackage -AllUsers | Where-Object { -not $before[$_.PackageFullName] })
$left = @(Get-AppxPackage -AllUsers | Where-Object { "$($_.Status)" -ne 'Ok' })
Write-Host "Store updates installed: $($new.Count). Not Ok now: $($left.Count)"
$left | ForEach-Object { Write-Host "  $($_.Name): $($_.Status). Reinstall it from the Store." }
if (-not $new) {
    Write-Host 'WARNING: the Store installed nothing, so some apps may still refuse to start. Check the internet, then run this again.'
}
