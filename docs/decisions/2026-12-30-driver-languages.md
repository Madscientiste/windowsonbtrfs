# The Windows part of the driver stays in C

Approved by Shaade on 30 December 2026.

## The problem

When Rust takes over btrfs, about 38,000 lines of C are left. They talk to Windows: requests, the file cache, rights,
sleep. Rust can't catch the exceptions that Windows' cache functions raise, so some C stays in any case.

## The options

- **Rust for everything, with Microsoft's library:** `windows-drivers-rs` calls itself not ready for production. It
  has only raw bindings for file systems, and it builds only on Windows.
- **Rust for everything, with our own bindings:** we would copy each Windows structure by hand. One wrong field
  damages memory without a message.
- **Rust for btrfs, C for Windows:** one small border connects them.

## The choice

Rust for btrfs, C for Windows, built on Linux as today. We tried the build: a Rust library for the target
`x86_64-pc-windows-gnu` links into `btrfs.sys`, without unwinding code. Since [step
1](../architecture.md#the-order-of-work), Windows starts with such a driver: see `tests/core-checks`.

The C code that stays gets [one home for each job](../homes.md).
