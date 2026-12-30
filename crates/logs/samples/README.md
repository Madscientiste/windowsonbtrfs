# Event logs from the lab

A real Windows 11 wrote these files in a lab VM on 30 December 2026. No file comes from a real computer. The names of the
computer in them are `LAB-VM` and two random names that Windows Setup made.

| File | What happened |
| --- | --- |
| `crash-ntfs.evtx` | A blue screen on NTFS, then a good start |
| `crash-btrfs.evtx` | The same blue screen on btrfs, with a slow disk and a missing driver before it, then a good start |

Both blue screens were made on purpose: a test program said that Windows can't live without it, then stopped.

- **On NTFS,** Windows saved the code `0xEF` in event 41 and in event 1001.
- **On btrfs,** event 41 has the code 0, and there is no event 1001.

To keep the files small, `wevtutil` copied only the events that the tests need, inside the VM:

```bat
wevtutil epl crash-System.evtx small.evtx /lf:true "/q:*[System[(EventID=12 or EventID=13 or EventID=41 or EventID=129 or EventID=153 or EventID=238 or EventID=1001 or EventID=6005 or EventID=6006 or EventID=6008 or EventID=7000 or EventID=7026 or EventID=7045)]]"
```
