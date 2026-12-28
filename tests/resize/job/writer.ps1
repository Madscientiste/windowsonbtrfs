# Writes files until the file $Stop exists, and lists each one in $Acked once Windows says it is safe.
# A file's number decides its content, so a check needs no copy. See run.ps1.
param([string]$Dir, [int]$Writer, [string]$Acked, [string]$Stop)
$ErrorActionPreference = 'Stop'
. "$(Split-Path -Parent $MyInvocation.MyCommand.Path)\content.ps1"
for ($n = $Writer * 100000; -not (Test-Path $Stop) -and $n -lt $Writer * 100000 + 1000; $n++) {
    $b = Content $n
    $f = [IO.File]::Create("$Dir\w$n.bin")
    $f.Write($b, 0, $b.Length)
    $f.Flush($true)
    $f.Close()
    "$n" | Out-File -Append -Encoding ascii $Acked
}
