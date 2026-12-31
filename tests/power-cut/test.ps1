# Writes files until the power goes. After the next start, each file that Windows had called safe must be there, whole.
# A file's number decides its content.
function FileBytes($n) {
    $random = [Random]::new($n)
    $bytes = New-Object byte[] ($random.Next(1, 400) * 1000)
    $random.NextBytes($bytes)
    , $bytes
}

function Change {
    $first = $Round * 100000
    for ($n = $first; ; $n++) {
        $bytes = FileBytes $n
        # Programs have two ways to ask for a safe save: a flush at the end, or a write-through file.
        if ($n % 2) {
            $file = [IO.File]::Create("$Dir\a$n.bin")
            $file.Write($bytes, 0, $bytes.Length)
            $file.Flush($true)
        } else {
            # With plain strings, 'WriteThrough' would pick another constructor, and mean "asynchronous".
            $file = [IO.FileStream]::new("$Dir\a$n.bin", [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None, 4096, [IO.FileOptions]::WriteThrough)
            $file.Write($bytes, 0, $bytes.Length)
        }
        $file.Close()
        Safe $n
        if ($n -eq $first + 20) { Ready }
        # Changes nobody waits for, so the cut lands in the middle of work on folders too.
        [IO.File]::WriteAllBytes("$Dir\u$n.tmp", $bytes)
        [IO.File]::Move("$Dir\u$n.tmp", "$Dir\u$n.moved")
        if ([IO.File]::Exists("$Dir\u$($n - 3).moved")) { [IO.File]::Delete("$Dir\u$($n - 3).moved") }
    }
}

function Check {
    $sha = [Security.Cryptography.SHA256]::Create()
    function Hash($bytes) { [BitConverter]::ToString($sha.ComputeHash($bytes)) }
    $safe = Get-Safe
    $lost = @(foreach ($n in $safe) {
        try { $same = (Hash ([IO.File]::ReadAllBytes("$Dir\a$n.bin"))) -eq (Hash (FileBytes ([int]$n))) } catch { $same = $false }
        if (-not $same) { $n }
    })
    if ($lost) { Fail "$($lost.Count) of $($safe.Count) safe files are lost or damaged, such as $($lost[0])" }
    else { Pass "all $($safe.Count) safe files are there" }
}
