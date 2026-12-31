# What a test or a try can answer with. The script that loads this has the function Tell, which shows one line.
$script:passed = 0
$script:failed = 0
function Pass($text) { $script:passed++; Tell PASS $text }
function Fail($text) { $script:failed++; Tell FAIL $text }
function Note($text) { Tell NOTE $text }
function Must($text, [scriptblock]$block) {
    try { & $block | Out-Null } catch { Fail "$text  $_"; return }
    Pass $text
}
