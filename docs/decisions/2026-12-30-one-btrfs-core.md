# One btrfs core, with no operating system inside

Approved by Shaade on 30 December 2026.

## The problem

The rules of btrfs are written four times. The driver, the boot loader and `crates/disk` each read the format by
themselves, and the installer formats with a program of WinBtrfs. When one copy gets a fix, the others don't. The
driver's copy also can't run without Windows, so each mistake in it takes minutes to see.

## The options

- **A core that calls its host:** it asks for a block through a function, and waits. This is easy to write. But then
  Rust waits inside a call into Windows, often with a lock held.
- **A core that never calls out for data:** it answers "I need this block". The host reads it and asks again.
- **A crate from others:** `lambutter` reads btrfs in a boot loader. It doesn't check the data of files, and almost
  nobody uses it.

## The choice

A core that never calls out for data, in three crates: the layouts, the reader, and the writer. The loader uses only
the first two, so it can't write by mistake.

Inside the driver, the core is not one object behind one lock. Windows' cache takes our lock for the whole disk
"shared" before it sends a write. If that write then needed the lock alone, the thread would wait for itself. So each
part of the state [has its own lock](../architecture-details.md#who-owns-what-in-the-driver).

The code may come from the C driver, so the core stays under the LGPL.
