# The content of file number $N: up to 400 KB that only depend on $N.
function Content([int]$N) {
    $r = [Random]::new($N)
    $b = New-Object byte[] ($r.Next(1, 400) * 1000)
    $r.NextBytes($b)
    , $b
}
