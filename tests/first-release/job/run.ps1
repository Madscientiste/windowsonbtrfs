param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
. "$job\window.ps1"
$updater = "$folder\wob-update.exe"
function Updates { @(& $updater @args)[-1] | ConvertFrom-Json }
function Running-Sum { (Get-FileHash "C:\Windows\System32\drivers\$((Updates settings).driver)").Hash }
function New-Loader { "$((Tool list).loader)".Contains((Get-Content "$job\loader.txt").Trim()) }
$new = (Get-FileHash "$job\releases\v1.0.0\btrfs.sys").Hash
function Start-Server {
    Remove-Item "$job\ready.txt" -ErrorAction SilentlyContinue
    Start-Process powershell.exe "-NoProfile -ExecutionPolicy Bypass -File $job\server.ps1" -WindowStyle Hidden
    foreach ($i in 1..60) { if (!(Test-Path "$job\ready.txt")) { Start-Sleep 1 } }
}
$start = 'first', 'second', 'fourth' | Where-Object { !(Test-Path "$job\$_.txt") } | Select-Object -First 1
'x' | Set-Content "$job\$start.txt"

function First {
    Start-Server
    $download = "$([Environment]::GetFolderPath('UserProfile'))\Downloads\WoB-Manager-Setup.exe"
    Copy-Item "$job\WoB-Manager-Setup.exe" $download
    Check 'the setup file works' ((Start-Process $download '--quiet' -Wait -PassThru).ExitCode -eq 0)
    Check 'the old driver runs' ((Running-Sum) -ne $new)
    Open-Window
    Wait-For 'An update for Windows on btrfs is ready' | Out-Null
    Shot 'home'
    Click 'See the update'
    Wait-For 'The first version with updates.' | Out-Null
    Shot 'update'
    Check 'the old boot loader runs' (!(New-Loader))
    Say "Windows knows about Secure Boot: $(Test-Path HKLM:\SYSTEM\CurrentControlSet\Control\SecureBoot\State)"
    Click 'Look for the key'
    Wait-For 'Version 1.0.0 is only partly installed' 120 | Out-Null
    Click 'Install'
    Check 'it asks first' ((Focus) -eq 'Cancel')
    Shot 'question'
    Press '+{TAB}{ENTER}'
    Wait-For 'Restart the PC to finish the update' 180 | Out-Null
    Shot 'installed'
    Check 'until the restart, the old driver runs' ((Running-Sum) -ne $new)
    Click 'Restart now'
    Start-Sleep 120
    Check 'the button restarts the PC' $false
}

function Second {
    Start-Server
    Check 'the new driver runs' ((Running-Sum) -eq $new)
    Check 'the new boot loader runs' (New-Loader)
    Open-Window
    Check 'Home offers nothing' (!(Find 'An update for Windows on btrfs is ready'))
    Click 'Updates'
    Click 'Check again'
    Wait-For 'Windows on btrfs is up to date' | Out-Null
    Shot 'after'
    Stop-Process $program
    Check 'the new driver takes a snapshot' ((Tool take 'After the update').event -eq 'taken')
    'before the sleep' | Set-Content C:\sleep.txt
    powercfg /h on
    powercfg /h /type full
    $drive = $Out.Substring(0, 1)
    Say 'going to sleep'
    Write-VolumeCache $drive
    $before = Get-Date
    shutdown /h
    # It can return before Windows goes down, and the PC then stays off for a while.
    while (((Get-Date) - $before).TotalSeconds -lt 45) { Start-Sleep 1 }
    Check 'the new driver wakes up from hibernation' ((Running-Sum) -eq $new -and (Get-Content C:\sleep.txt) -eq 'before the sleep')
    'after the sleep' | Set-Content C:\sleep.txt
}

function Fourth {
    Start-Server
    Check 'this is the snapshot from before the update' (!(Tool list).runs_normal -and !(Test-Path C:\sleep.txt))
    Check 'the old driver runs again' ((Running-Sum) -ne $new)
    Open-Window
    Wait-For 'An update for Windows on btrfs is ready' | Out-Null
    Check 'the same version is offered again, once' (@((Updates check --now).new).Count -eq 1)
    Check 'nothing was installed by itself' ((Running-Sum) -ne $new -and !(Updates settings).restart)
    Shot 'back'
    Stop-Process $program
}

try { & $start } catch { Check "$_ $($_.ScriptStackTrace)" $false }
Say "$start done"
