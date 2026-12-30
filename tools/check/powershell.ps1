# Runs PSScriptAnalyzer on the files that come in, one path per line. Each finding is one line: path, tab, text.
$ErrorActionPreference = 'Stop'
foreach ($file in $input) {
    foreach ($found in Invoke-ScriptAnalyzer -Path "/repo/$file" -Settings "$PSScriptRoot/powershell.psd1") {
        "$file`tline $($found.Line): $($found.RuleName): $($found.Message -replace '\s+', ' ')"
    }
}
