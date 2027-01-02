param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
$tool = "$folder\wob-update.exe"
function Asked { @(Get-Content "$job\requests.txt" -ErrorAction SilentlyContinue).Count }
function Damaged { @(Get-AppxPackage -AllUsers | Where-Object { "$($_.Status)" -match 'Modified|NeedsRemediation' } | ForEach-Object Name) }
function Found($updates) { $updates.new.version -join ' ' }

try {
    New-Item -ItemType Directory $folder | Out-Null
    Copy-Item "$job\no-key.exe" $tool
    Check 'without a key, updates are not ready' (!(Tool check --now).ready)
    Copy-Item "$job\wob-update.exe" $tool

    '0.1.0', '0.2.0', '0.3.0' | Set-Content "$job\list.txt"
    $server = Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File $job\server.ps1" -PassThru -WindowStyle Hidden
    foreach ($i in 1..60) { if (!(Test-Path "$job\ready.txt")) { Start-Sleep 1 } }
    Check 'the settings ask nothing' ((Found (Tool settings)) -eq '' -and (Asked) -eq 0)
    $first = Tool check
    Check 'it finds the newer ones, the newest first, and its own for the older driver' ((Found $first) -eq '0.3.0 0.2.0 0.1.0')
    Check 'it says what changed' ($first.new[0].changes[0] -eq 'The window shows updates.' -and $first.new[0].size -eq 5000)
    $asked = Asked
    Check 'it knows that GitHub answered' ($first.checked -and $first.answered -eq $first.checked)
    Check 'it asked for the list, and for two files of each' ($asked -eq 7)
    Check 'the same day, it remembers' ((Found (Tool check)) -eq '0.3.0 0.2.0 0.1.0' -and (Asked) -eq $asked)
    Get-Content "$job\requests.txt" | ForEach-Object { Say "  $_" }
    $plain = '^GET \S+ Connection=Keep-Alive Host=127\.0\.0\.1:8080 User-Agent=WoB Manager$'
    Check 'each request is plain' (!(Get-Content "$job\requests.txt" | Where-Object { $_ -notmatch $plain }))

    '0.3.0', '0.4.0' | Set-Content "$job\list.txt"
    $wrong = Tool check --now
    Check 'a wrong signature is refused, and named' ($wrong.event -eq 'error' -and $wrong.message -match '0\.4\.0')
    $after = Tool settings
    Check 'a refused release counts as no answer' ($after.answered -lt $after.checked)
    Check 'what it found before stays' ((Found (Tool settings)) -eq '0.3.0 0.2.0 0.1.0')
    # Who can write there could still not make a release.
    Copy-Item "$job\releases\v0.4.0\update.json" "$folder\updates\0.4.0.json"
    Copy-Item "$job\releases\v0.4.0\update.json.minisig" "$folder\updates\0.4.0.minisig"
    Check 'a wrong one in the folder does not count either' ((Tool settings).event -eq 'error')
    Remove-Item "$folder\updates\0.4.0.*"

    # Windows marks a damaged app the same way.
    [Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime] | Out-Null
    $calculator = Get-AppxPackage Microsoft.WindowsCalculator
    (New-Object Windows.Management.Deployment.PackageManager).SetPackageStatus($calculator.PackageFullName, 'Modified')
    $damaged = Damaged
    Check "the check counts the damaged Store apps: $($damaged.Count)" ($damaged -contains $calculator.Name -and (& $tool check | Select-Object -First 1 | ConvertFrom-Json).damaged -eq $damaged.Count)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $repaired = Tool repair-store-apps
    Check "the repair leaves none, after $([int]$clock.Elapsed.TotalSeconds) seconds" ($repaired.event -eq 'store_apps' -and $repaired.damaged -eq 0 -and !(Damaged))
    Start-Process "shell:AppsFolder\$($calculator.PackageFamilyName)!App"
    foreach ($i in 1..30) { if (!(Get-Process CalculatorApp -ErrorAction SilentlyContinue)) { Start-Sleep 1 } }
    Check 'the repaired Calculator starts, without a restart' (Get-Process CalculatorApp -ErrorAction SilentlyContinue)

    '0.3.0' | Set-Content "$job\list.txt"
    Tool settings --check off | Out-Null
    $asked = Asked
    Set-Date (Get-Date).AddDays(2) | Out-Null
    Check 'turned off, it never asks' ((Found (Tool check)) -eq '0.3.0 0.2.0 0.1.0' -and (Asked) -eq $asked)
    Check 'turned on, it asks again on another day' ((Tool settings --check on).on -and (Found (Tool check)) -eq '0.3.0' -and (Asked) -eq $asked + 3)
    Stop-Process $server
    Check 'without a server, it says so' ((Tool check --now).event -eq 'error')
    $after = Tool check
    Check 'the next start of the window still knows it' ($after.answered -gt 0 -and $after.answered -lt $after.checked)
    Check 'and what it found stays' ((Found $after) -eq '0.3.0')
    # A new PC that never got an answer.
    Remove-ItemProperty HKLM:\SOFTWARE\WindowsOnBtrfs LastGoodUpdateCheck
    Tool check --now | Out-Null
    Check 'a first look that fails is known too' ((Tool settings).answered -eq 0)
    # As after a power cut.
    'half' | Set-Content "$folder\updates\0.3.0.json"
    Check 'a damaged list does not stop the next check' ((Tool settings).event -eq 'error' -and (Tool check).event -eq 'updates')
} catch {
    Check "$_ $($_.ScriptStackTrace)" $false
}
Say 'all done'
