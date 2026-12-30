# Runs PSScriptAnalyzer on the files that come in, one path per line. Each finding is one line: path, tab, text.
# A line without a text says that the file was read.
$ErrorActionPreference = 'Stop'
foreach ($file in $input) {
    "$file`t"
    foreach ($found in Invoke-ScriptAnalyzer -Path ([WildcardPattern]::Escape("/repo/$file")) -Settings "$PSScriptRoot/powershell.psd1") {
        "$file`tline $($found.Line): $($found.RuleName): $($found.Message -replace '\s+', ' ')"
    }
}
