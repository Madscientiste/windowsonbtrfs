# Drives the real window through UI Automation, which screen readers use too, and with real keys. Load it with a dot. It
# needs $folder, $Out and the function Say.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$ui = [Windows.Automation.AutomationElement]
$children = [Windows.Automation.TreeScope]::Descendants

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
function Open-Window($shows = '* free on C:') {
    $script:program = Start-Process "$folder\wob-manager.exe" -PassThru
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        $program.Refresh()
        if ($program.MainWindowHandle -ne 0) { break }
    }
    # Keys go to the window in front.
    (New-Object -ComObject WScript.Shell).AppActivate($program.Id) | Out-Null
    Wait-For $shows | Out-Null
}
