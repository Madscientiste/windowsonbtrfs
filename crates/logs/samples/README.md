# Logs from the lab

A real Windows 11 and our real boot loader wrote these files in lab VMs on 30 December 2026. No file comes from a real
computer. The names of the computer in them are `LAB-VM` and two random names that Windows Setup made.

| File | What happened |
| --- | --- |
| `crash-ntfs.evtx` | A blue screen on NTFS, then a good start |
| `crash-btrfs.evtx` | The same blue screen on btrfs, with a slow disk and a missing driver before it, then a good start |
| `boot.log` | The log of our boot loader (commit 883226e) for the four starts below. Only its first 10 KB, because the rest is empty |
| `refused-wake.evtx` | The events of the same four starts |

**The four starts:**

1. Windows started, then hibernated. Linux changed its disk.
2. The loader started Windows to wake it. Windows refused, and the computer started again after 24 seconds.
3. Windows started fresh. Then the power was cut.
4. Windows started normally.

**The blue screens** were made on purpose: a test program said that Windows can't live without it, then stopped.

- **On NTFS,** Windows saved the code `0xEF` in event 41 and in event 1001.
- **On btrfs,** event 41 has the code 0, and there is no event 1001.

To keep the files small, `wevtutil` copied only the events that the tests need, inside the VM:

```bat
wevtutil epl crash-System.evtx small.evtx /lf:true "/q:*[System[(EventID=12 or EventID=13 or EventID=41 or EventID=129 or EventID=153 or EventID=238 or EventID=1001 or EventID=6005 or EventID=6006 or EventID=6008 or EventID=7000 or EventID=7026 or EventID=7045)]]"
```
