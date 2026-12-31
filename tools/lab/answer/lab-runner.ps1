# Runs at every logon. If a disk labelled LABJOB is attached, runs its job\run.ps1 and
# keeps the output on that disk. The job asks for a reboot by creating job\reboot; the
# runner then starts it again after the next logon. Otherwise the VM shuts down when the
# job ends, and the host reads the results from the disk.
$vol = Get-Volume | Where-Object FileSystemLabel -eq 'LABJOB'
if (-not $vol) { exit 0 }
$job = $vol.DriveLetter + ':\job'
$out = $vol.DriveLetter + ':\out'
if (Test-Path "$job\done") { exit 0 }
New-Item -ItemType Directory -Force $out | Out-Null
$n = (Get-ChildItem $out -Filter 'transcript-*.txt' -ErrorAction SilentlyContinue).Count + 1
Start-Transcript "$out\transcript-$n.txt"
# Before the job, because a job can end in a power cut. tools/lab/update-driver.sh makes this file.
# It takes up to a second, so a benchmark puts "no-report" in its job.
if ((Test-Path C:\lab\loaded-driver.dll) -and -not (Test-Path "$job\no-report")) {
    # From memory: Windows would lock the file, and update-driver.sh replaces it.
    try {
        [void][Reflection.Assembly]::Load([IO.File]::ReadAllBytes('C:\lab\loaded-driver.dll'))
        $driver = [LoadedDriver]::Report()
    } catch { $driver = "error: $_" }
    $driver | Out-File -Append -Encoding ascii "$out\driver.txt"
    Write-VolumeCache $vol.DriveLetter
}
try {
    & "$job\run.ps1" -Out $out
    "exit-ok" | Out-File -Append "$out\status.txt"
} catch {
    "exit-error: $_" | Out-File -Append "$out\status.txt"
    $_ | Out-File -Append "$out\error.txt"
}
Stop-Transcript
if (Test-Path "$job\reboot") {
    Remove-Item "$job\reboot"
    Restart-Computer -Force
} else {
    New-Item -ItemType File "$job\done" | Out-Null
    Stop-Computer -Force
}
