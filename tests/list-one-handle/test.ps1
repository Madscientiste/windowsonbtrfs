# Four threads list one folder at the same time.
Add-Type -Path "$PSScriptRoot\ListOneHandle.cs"
function Change {
    Note 'each thread lists for a pattern of its own'
    Pass "$([ListOneHandle]::OwnPatterns($Dir, $Seconds / 2)) lists, and each fits its pattern"
    Note 'the threads share each list'
    Pass "$([ListOneHandle]::SharedLists($Dir, $Seconds / 2)) lists, and the threads together got each name once"
}
