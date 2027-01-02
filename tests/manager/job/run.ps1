# Works the real window, with window.ps1. wob-snapshot.exe then says whether it happened.
param([string]$Out)
$job = $PSScriptRoot
. "$job\tool.ps1"
. "$job\window.ps1"
# Gives back how it ended.
function Setup($exe) { (Start-Process $exe (@('--quiet') + $args) -Wait -PassThru).ExitCode }

# Runs the setup in a folder with copies of libraries beside it. Gives back which of them a program loaded.
function Setup-Beside($libraries) {
    $downloads = 'C:\lab\downloads'
    New-Item -ItemType Directory -Force $downloads | Out-Null
    Copy-Item "$job\WoB-Manager-Setup.exe" $downloads
    foreach ($name in $libraries) { Copy-Item "C:\Windows\System32\$name" $downloads -ErrorAction SilentlyContinue }
    $log = 'C:\lab\loads.etl'
    # 0x40: each library that a program loads
    logman start wobloads -p Microsoft-Windows-Kernel-Process 0x40 -o $log -bs 256 -nb 64 256 -ets | Out-Null
    $code = Setup "$downloads\WoB-Manager-Setup.exe"
    logman stop wobloads -ets | Out-Null
    $log = (Get-ChildItem 'C:\lab\loads*.etl')[0].FullName
    $loads = @(Get-WinEvent -Path $log -Oldest | Where-Object Id -EQ 5 | ForEach-Object { $_.Properties.Value -like '*.*' })
    @{ Code = $code; All = $loads.Count; Beside = @($loads | Where-Object { $_ -like '*\lab\downloads\*.dll' }) }
}
function Labels { @((Tool list).snapshots | ForEach-Object label) }

try {
    if (!(Test-Path "$job\first.txt")) {
        'x' | Set-Content "$job\first.txt"
        $setup = "$job\WoB-Manager-Setup.exe"
        Check 'an unknown word changes nothing' ((Setup $setup '/?') -eq 1 -and !(Test-Path $folder))
        # The ones that the setup names, and the ones that Windows loads later, for the Start menu.
        $did = Setup-Beside (@(Get-Content "$job\libraries.txt") + 'propsys.dll', 'cfgmgr32.dll', 'profapi.dll', 'linkinfo.dll', 'cscapi.dll')
        Check "each library comes from System32: $($did.All) loaded, beside the setup: $($did.Beside)" ($did.Code -eq 0 -and $did.All -gt 20 -and !$did.Beside)
        $settings = Tool settings
        Check 'the setup turns the automatic snapshots on, with 4 weekly ones' ($settings.daily -and $settings.weekly -eq 4)
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut('C:\ProgramData\Microsoft\Windows\Start Menu\Programs\WoB Manager.lnk')
        Check 'the line in the Start menu opens the window' (Test-Path $link.TargetPath)
        Check 'a licence text is beside it' (Test-Path "$folder\licences\blood-LICENSE")
        [Drawing.Icon]::ExtractAssociatedIcon($link.TargetPath).ToBitmap().Save("$Out\icon.png")
        foreach ($at in 'C:\Snapshots', 'C:\Snapshots\Daily', $folder) {
            Check "only administrators can change $at" (!((icacls $at) -match '(Users|Everyone):.*[MFW]'))
        }
        Tool settings --daily off | Out-Null
        $whole = (Get-FileHash "$folder\licences\README.md").Hash
        'old' | Set-Content "$folder\licences\README.md"
        Setup $setup | Out-Null
        $same = (Get-FileHash "$folder\licences\README.md").Hash -eq $whole
        Check 'the setup again brings new files and leaves the settings' ($same -and !(Tool settings).daily)
        Check 'no half file is left' (!(Get-ChildItem $folder -Recurse -Filter *.new))

        $app = Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WindowsOnBtrfsManager
        Check 'Windows lists it as an installed app' ($app.DisplayName -eq 'WoB Manager' -and $app.UninstallString -eq "`"$folder\wob-setup.exe`" --remove")
        Check 'the list has its version' ($app.DisplayVersion -eq '1.0.0')
        Set-ItemProperty $app.PSPath DisplayVersion '1.0.1'
        Check 'an older setup changes nothing' ((Setup $setup) -eq 1)
        Tool settings --daily on --keep 30 | Out-Null
        Tool take 'Stays' | Out-Null
        Check 'removing it works' ((Setup "$folder\wob-setup.exe" --remove) -eq 0)
        $left = @($folder, $link.FullName, $app.PSPath) | Where-Object { Test-Path $_ }
        $task = Get-ScheduledTask 'Windows on btrfs daily snapshot' -ErrorAction SilentlyContinue
        Check "nothing of it is left: $left $task" (!$left -and !$task)
        Check 'the snapshots stay' ([bool](Get-ChildItem C:\Snapshots -Filter '* Stays'))
        Check 'the setup works after that' ((Setup $setup) -eq 0 -and (Tool settings).daily)
        Check 'the number of daily ones is still 30' ((Tool settings).keep -eq 30)
        Tool settings --daily off --keep 7 | Out-Null
        Tool delete ((Tool list).snapshots | Where-Object label -EQ 'Stays').id | Out-Null
        # The window must take this one from System32, or it does not start.
        'not a DLL' | Set-Content "$folder\dxgi.dll"
        Open-Window
        Check 'Home asks for the first snapshot' ((Find "You can't undo changes to Windows yet").Count -eq 1)

        Click 'Take a snapshot'
        Check 'the name has the focus' ((Focus) -eq 'Name')
        Press 'a/b'
        Check 'a wrong name is explained' ((Find "A name can't contain*").Count -eq 1)
        Press '{BACKSPACE 3}From the window{ENTER}'
        Wait-For 'Snapshot taken' | Out-Null
        Check 'take works, with only the keyboard' ((Labels) -contains 'From the window')
        Shot 'taken'
        Click 'Take a snapshot'
        Press '{ESC}'
        Check 'Escape closes the dialog' ((Find 'Cancel').Count -eq 0 -and (Labels).Count -eq 2)

        Check 'Home says that there is a way back' ((Find 'You can undo changes to Windows').Count -eq 1)
        # This VM has no internet.
        Click 'Updates'
        Wait-For 'Try again' 90 | Out-Null
        Check 'without internet, Updates says what to do' ((Find 'Check your internet connection*') -and !(Find '*Error*'))
        # It asks once a day, so the window that opens now does not ask again.
        Stop-Process $program
        Open-Window
        Wait-For "We couldn't check for updates" | Out-Null
        Check 'opened again, Home still knows that the check failed' (!(Find '*is up to date'))

        # Windows' text size counts when the window opens.
        $entry = (Find 'Help')[0].Current.BoundingRectangle.Height
        $accessibility = 'HKCU:\Software\Microsoft\Accessibility'
        if (!(Test-Path $accessibility)) { New-Item $accessibility | Out-Null }
        Set-ItemProperty $accessibility TextScaleFactor 150 -Type DWord
        Stop-Process $program
        Open-Window
        $large = (Find 'Help')[0].Current.BoundingRectangle.Height
        Check "the window follows Windows' text size: a menu entry grew from $entry to $large" ($large -eq 1.5 * $entry)
        Set-ItemProperty $accessibility TextScaleFactor 100
        Stop-Process $program
        Open-Window

        Click 'Help'
        Wait-For 'Save' 60 | Out-Null
        $logs = & "$folder\wob-logs.exe" --json | ConvertFrom-Json
        Check "Help says how the last start went: $($logs.answer)" ((Find $logs.answer).Count -eq 1)
        Click 'Save'
        Wait-For 'It is on your desktop: WoB report *' 60 | Out-Null
        Shot 'help'
        $report = Get-ChildItem 'C:\Users\Public\Desktop\WoB report *.txt'
        Check 'the report is on the desktop, in words' ($report.Count -eq 1 -and (Get-Content -Raw $report) -notmatch '^\{' -and (Get-Content -Raw $report) -match 'Windows runs now')

        Click 'Snapshots'
        Click 'Actions for From the window*'
        Check 'the menu opens on Delete' ((Focus) -eq 'Delete')
        Press '{ESC}'
        Check 'Escape closes the menu and goes back to its button' ((Focus) -like 'Actions for From the window*')
        Press '{ENTER}{ENTER}'
        Check 'the question names the snapshot' ((Find 'From the window, Today*').Count -eq 1)
        Check 'Cancel has the focus' ((Focus) -eq 'Cancel')
        Press '{ENTER}'
        Check 'Enter on Cancel deletes nothing' ((Find 'Cancel').Count -eq 0 -and (Labels) -contains 'From the window')
        Click 'Actions for From the window*'
        Click 'Delete'
        Press '+{TAB}'
        Check 'Shift and Tab goes to Delete' ((Focus) -eq 'Delete')
        Press '{ENTER}'
        Wait-For 'Deleting the snapshot... *files are gone*' 60 | Out-Null
        Shot 'deleting'
        $slowest = 0.0
        $said = Get-Date
        while (!(Find 'Snapshot deleted') -and !$program.HasExited) {
            # Ten minutes without a word ends the test, and a busy computer needs longer.
            if ((Get-Date) -gt $said.AddMinutes(1)) { Say "still busy: $((Find 'Deleting the snapshot... *').Current.Name)"; $said = Get-Date }
            # Windows waits up to 5 seconds for the answer.
            $time = Measure-Command { $program.Refresh(); $program.Responding }
            $slowest = [Math]::Max($slowest, $time.TotalSeconds)
            Start-Sleep 1
        }
        Check "the window answers during a deletion, after $slowest s at most" ($slowest -lt 1)
        Check 'delete works' ((Labels) -notcontains 'From the window')

        # The window takes no click while it reads the list, and this button is off until then.
        Wait-For 'Take a snapshot' 120 | Out-Null
        $switch = (Find 'Automatic snapshots' | Where-Object { $_.Current.ControlType.ProgrammaticName -like '*CheckBox' })
        $switch.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
        foreach ($i in 1..60) { if ((Tool settings).daily) { break }; Start-Sleep 1 }
        Click 'Show the automatic snapshots'
        Click 'Daily, Keep 7'
        Press '{DOWN}{ENTER}'
        foreach ($i in 1..60) { $settings = Tool settings; if ($settings.keep -eq 14) { break }; Start-Sleep 1 }
        Check 'the settings are saved' ($settings.daily -and $settings.keep -eq 14)
        Tool settings --daily off | Out-Null
        Shot 'settings'
        Click 'Settings'
        Click 'App theme, *'
        Press '{UP}{ENTER}'
        Start-Sleep 2
        Check 'the theme is saved' ((Get-ItemProperty HKCU:\Software\WindowsOnBtrfs).Theme -eq 2)
        Shot 'dark'
        Tool take 'To start' | Out-Null
        Stop-Process $program
        Say 'first done'
        return
    }
    if (!(Test-Path "$job\second.txt")) {
        'x' | Set-Content "$job\second.txt"
        Check 'a copy runs, and is not the normal Windows' (!(Tool list).runs_normal)
        Check 'the daily run does nothing in a snapshot' ((Tool daily).event -eq 'skipped')
        Check 'the copy is in the folder that the guide names' (Test-Path 'C:\$Root\Snapshots\* Copy of *')
        Open-Window 'You are trying a snapshot'
        Check 'Home offers the way back' (@(Wait-For 'Restart and return').Count -eq 1)
        Shot 'copy'
        Click 'Keep this Windows'
        Check 'Cancel has the focus here too' ((Focus) -eq 'Cancel')
        Press '+{TAB}{ENTER}'
        Wait-For 'The PC starts this Windows from now on' | Out-Null
        Check 'keep works' (Tool list).runs_normal
        Start-Sleep 2
        Check 'the window no longer offers it' ((Find 'Keep this Windows').Count -eq 0)
        Stop-Process $program
        Say 'second done'
        return
    }
    $list = Tool list
    Check 'the kept Windows starts' ($list.runs_normal -and $list.snapshots[0].kind -eq 'copy')
    # Somebody closes the window halfway: wob-resize waits there, and then it has nobody to tell.
    $env:WOB_RESIZE_PAUSE = '60'
    Open-Window
    Click 'Drives'
    Click 'Make it bigger'
    Check 'the question says both sizes' ((Find 'It grows from * GB to * GB').Count -eq 1)
    Shot 'grow'
    Press '+{TAB}{ENTER}'
    foreach ($i in 1..60) { if (!(Get-Process wob-resize -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 } }
    Stop-Process $program
    # The setup waits for this one too.
    Wait-Process wob-update -Timeout 30 -ErrorAction SilentlyContinue
    Check 'it still works when the window closes' ([bool](Get-Process wob-resize -ErrorAction SilentlyContinue))
    Check 'the setup changes nothing while it works' ((Setup "$job\WoB-Manager-Setup.exe") -eq 1)
    Wait-Process wob-resize -Timeout 120 -ErrorAction SilentlyContinue
    $c = & "$folder\wob-resize.exe" --json show C: | ConvertFrom-Json
    Check "C: has all the space behind it: $($c.file_system) of $($c.partition.size), $($c.free_after) left" ($c.file_system -eq $c.partition.size -and $c.free_after -lt 1MB)
    Open-Window
    Click 'Drives'
    Check 'the page no longer offers it' ((Wait-For 'Less than 1 GB is free right behind it') -and !(Find 'Make it bigger'))
    Say 'third done'
} catch { Say "FAIL: $_ $($_.InvocationInfo.PositionMessage)" }
