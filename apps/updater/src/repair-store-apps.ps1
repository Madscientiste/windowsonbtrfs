# Repairs the Store packages that a driver before December 30, 2026 flagged "Modified, NeedsRemediation".
# "wob-update repair-store-apps" runs it, as an administrator.
# Windows could not check these packages then, but their files did not change. This checks each file against the
# hashes that the package lists in AppxBlockMap.xml, and clears the flag only when all of them match.
# A package with a changed file keeps its flag. Then it asks the Store to update every app, which also replaces those.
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
Write-Host "$($flagged.Count - $kept) of $($flagged.Count) repaired"

# With the frameworks Ok again, Store updates install. Each update is checked again, and gets the marks that the driver
# now keeps. Windows does this in the background, and later by itself when there is no internet.
try {
    Get-CimInstance -Namespace root\cimv2\mdm\dmmap -ClassName MDM_EnterpriseModernAppManagement_AppManagement01 |
        Invoke-CimMethod -MethodName UpdateScanMethod | Out-Null
} catch { Write-Host "The Store did not look for updates: $($_.Exception.Message)" }
