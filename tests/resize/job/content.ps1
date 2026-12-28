# The content of file number $N: up to 400 KB that only depend on $N.
function Content([int]$N) {
    $r = [Random]::new($N)
    $b = New-Object byte[] ($r.Next(1, 400) * 1000)
    $r.NextBytes($b)
    , $b
}

# Writes 12 files of 64 MB that only depend on their number, and says Windows has them safe. Written
# before a shrink, they land in the free space past the new end, so the driver has to move them.
function WriteLarge([string]$Dir) {
    for ($n = 0; $n -lt 12; $n++) {
        $b = Large $n
        $f = [IO.File]::Create("$Dir\large$n.bin")
        $f.Write($b, 0, $b.Length)
        $f.Flush($true)
        $f.Close()
    }
}
function Large([int]$N) {
    $b = New-Object byte[] (64MB)
    [Random]::new(1000000 + $N).NextBytes($b)
    , $b
}
# The numbers of the large files whose content is wrong.
function BadLarge([string]$Dir) {
    $sha = [Security.Cryptography.SHA256]::Create()
    for ($n = 0; $n -lt 12; $n++) {
        try { $same = [BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes("$Dir\large$n.bin"))) -eq [BitConverter]::ToString($sha.ComputeHash((Large $n))) }
        catch { $same = $false }
        if (-not $same) { $n }
    }
}
