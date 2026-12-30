# A small Rust loader, with Quibble as the backup

Approved by Shaade on 30 December 2026.

## The problem

Our loader can start Windows in two ways. Normally it gives the firmware access to btrfs, and Microsoft's loader
starts Windows. As a backup, it loads Windows alone. That second way needs private structures of Windows, which change
with new versions. Of its 29,000 lines, about 16,600 only serve the backup start, and 10,300 the normal one.

## The options

- **Both ways in Rust:** nothing is lost, and we write 16,600 difficult lines again for a rare case.
- **Only the normal way:** the least code. But then two starts fail: a snapshot that was hibernated, and Secure Boot
  without the policy file for our driver.
- **The normal way in Rust, and Quibble beside it:** the backup keeps working, with one small change.

## The choice

The normal way in Rust, and Quibble beside it as a second file.

- **Quibble's old reader limits `C:`.** It refuses a disk with a feature that it doesn't know. So `C:` gets no such
  feature as long as Quibble may have to start it.
- **Quibble needs one small change:** it must accept the choice that was made in the first menu.
- **When it can go:** when both cases have another answer, and nobody needed the backup start for six months. For the
  first case, we can try to hide `hiberfil.sys` of the snapshot, so that Microsoft's loader starts it fresh.
