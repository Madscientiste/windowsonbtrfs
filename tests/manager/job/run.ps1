# Drives the real window through UI Automation, which screen readers use too, and with real keys.
# wob-snapshot.exe then says whether it happened.
param([string]$Out)
$ErrorActionPreference = 'Stop'
$job = Split-Path -Parent $MyInvocation.MyCommand.Path
$folder = 'C:\Program Files\Windows on btrfs'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$ui = [Windows.Automation.AutomationElement]
$children = [Windows.Automation.TreeScope]::Descendants
function Say($text) { $text | Out-File -Append -Encoding ascii "$Out\results.txt" }
function Check($what, $ok) { Say "$(if ($ok) { 'ok' } else { 'FAIL' }): $what" }
function Tool { @(& "$folder\wob-snapshot.exe" --json @args)[-1] | ConvertFrom-Json }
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

# The controls whose name is like this, that can be used now.
# The window is asked for each time: a view of it from its first moments stays empty.
function Find($name) {
    $all = $ui::FromHandle($program.MainWindowHandle).FindAll($children, [Windows.Automation.Condition]::TrueCondition)
    @($all | Where-Object { $_.Current.Name -like $name -and $_.Current.IsEnabled })
}
function Wait-For($name, $seconds = 30) {
    foreach ($i in 1..($seconds * 4)) {
        $found = Find $name
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    }
    Shot 'missing'
    Say "shown: $((Find '?*' | ForEach-Object { $_.Current.Name }) -join ' | ')"
    throw "the window never showed $name"
}
function Click($name) {
    $pattern = [Windows.Automation.InvokePattern]::Pattern
    $buttons = @(Wait-For $name | Where-Object { $_.GetSupportedPatterns() -contains $pattern })
    $buttons[0].GetCurrentPattern($pattern).Invoke()
    Start-Sleep -Milliseconds 700
}
function Press($keys) { [Windows.Forms.SendKeys]::SendWait($keys); Start-Sleep -Milliseconds 700 }
function Focus { $ui::FocusedElement.Current.Name }
function Shot($name) {
    $size = [Windows.Forms.SystemInformation]::PrimaryMonitorSize
    $b = New-Object Drawing.Bitmap $size.Width, $size.Height
    [Drawing.Graphics]::FromImage($b).CopyFromScreen(0, 0, 0, 0, $b.Size)
    $b.Save("$Out\$name.png")
}
function Open-Window {
    $exe = Get-ChildItem "$folder\*.exe" | Where-Object Name -NotIn 'wob-snapshot.exe', 'wob-setup.exe'
    $script:program = Start-Process $exe.FullName -PassThru
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        $program.Refresh()
        if ($program.MainWindowHandle -ne 0) { break }
    }
    # Keys go to the window in front.
    (New-Object -ComObject WScript.Shell).AppActivate($program.Id) | Out-Null
    Wait-For '* free on C:' | Out-Null
}

try {
    if (!(Test-Path "$job\first.txt")) {
        'x' | Set-Content "$job\first.txt"
        $setup = "$job\WoB-Manager-Setup.exe"
        Check 'an unknown word changes nothing' ((Setup $setup '/?') -eq 1 -and !(Test-Path $folder))
        # The ones that the setup names, and the ones that Windows loads later, for the Start menu.
        $did = Setup-Beside (@(Get-Content "$job\libraries.txt") + 'propsys.dll', 'cfgmgr32.dll', 'profapi.dll', 'linkinfo.dll', 'cscapi.dll')
        Check "each library comes from System32: $($did.All) loaded, beside the setup: $($did.Beside)" ($did.Code -eq 0 -and $did.All -gt 20 -and !$did.Beside)
        Check 'the setup turns the daily snapshots on' (Tool settings).daily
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
        Check 'Home says that there is no way back yet' ((Find "You can't go back yet").Count -eq 1)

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

        Check 'Home says that there is a way back' ((Find 'You can go back').Count -eq 1)

        Click 'Snapshots'
        Click 'More for From the window*'
        Check 'the menu opens on Delete' ((Focus) -eq 'Delete')
        Press '{ESC}'
        Check 'Escape closes the menu and goes back to its button' ((Focus) -like 'More for From the window*')
        Press '{ENTER}{ENTER}'
        Check 'the question names the snapshot' ((Find 'From the window, Today*').Count -eq 1)
        Check 'Cancel has the focus' ((Focus) -eq 'Cancel')
        Press '{ENTER}'
        Check 'Enter on Cancel deletes nothing' ((Find 'Cancel').Count -eq 0 -and (Labels) -contains 'From the window')
        Click 'More for From the window*'
        Click 'Delete'
        Press '+{TAB}'
        Check 'Shift and Tab goes to Delete' ((Focus) -eq 'Delete')
        Press '{ENTER}'
        Wait-For 'Deleting the snapshot... *files are gone*' 60 | Out-Null
        Shot 'deleting'
        $slowest = 0.0
        while (!(Find 'Snapshot deleted') -and !$program.HasExited) {
            # Windows waits up to 5 seconds for the answer.
            $time = Measure-Command { $program.Refresh(); $program.Responding }
            $slowest = [Math]::Max($slowest, $time.TotalSeconds)
            Start-Sleep 1
        }
        Check "the window answers during a deletion, after $slowest s at most" ($slowest -lt 1)
        Check 'delete works' ((Labels) -notcontains 'From the window')

        $switch = (Find 'Daily snapshots' | Where-Object { $_.Current.ControlType.ProgrammaticName -like '*CheckBox' })
        $switch.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
        Start-Sleep 5
        Click 'Show the daily snapshots'
        Click 'Keep the last, 7 days'
        Press '{DOWN}{ENTER}'
        Start-Sleep 3
        $settings = Tool settings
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
        Open-Window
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
    Say 'third done'
} catch { Say "FAIL: $_ $($_.InvocationInfo.PositionMessage)" }
