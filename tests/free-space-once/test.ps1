# Each time btrfs saves, it writes the list of free space of each changed chunk (a part of the disk, often 1 GB). The list of
# a chunk with file data can't change during that, so the driver must write it only once.
# Only a driver from DEFINE=COUNT_SPACE_SAVES system/driver/build.sh counts that. Others only get their files compared.
Add-Type -Path "$PSScriptRoot\Saves.cs"
$rounds = 10

function Change {
    'x' | Set-Content "$Dir\count.txt"
    $before = [Saves]::Count("$Dir\count.txt")
    [Saves]::Churn($Dir, $rounds)
    $after = [Saves]::Count("$Dir\count.txt")
    if (!$after) { Note 'this driver does not count its saves'; return }
    $all, $again = ($after[0] - $before[0]), ($after[1] - $before[1])
    if ($all -lt $rounds) { Fail "only $all lists of data chunks were saved, so this proves nothing" }
    elseif ($again) { Fail "$again of $all lists of data chunks were saved again without a change" }
    else { Pass "each of the $all lists of data chunks was saved once" }
}

function Check {
    $wrong = [Saves]::Wrong($Dir, $rounds)
    if ($wrong) { Fail "$wrong files have other content" } else { Pass "all $(1000 * $rounds) files have their content" }
}
