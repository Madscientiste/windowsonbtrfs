# Toolchain survey: Windows on btrfs

Research date: 2026-12-26. This survey looks for the tools for a [rewrite in Rust](../roadmap.md#bigger-projects). It covers a UEFI boot loader, a Windows kernel filesystem driver, and a proven btrfs disk checker.

**What we chose since then:** [Rust for btrfs and C for Windows](../decisions/2026-12-30-driver-languages.md), built on Linux, with [a btrfs core of our own](../decisions/2026-12-30-one-btrfs-core.md).

All claims below come from primary repositories, release feeds, or crate manifests checked on 2026-12-26. Any claim that could not be verified directly is marked as unverified.

## 1. UEFI in Rust

**Answer:** The `uefi` crate (`0.42.0`, 2026-12-06) handles UEFI firmware calls well, while jumping to a non-UEFI kernel still needs your own page tables and assembly.

### State of `rust-osdev/uefi-rs`

UEFI (Unified Extensible Firmware Interface) is the modern PC firmware that replaces legacy BIOS. A crate is a Rust library or package.

- **Version and maintenance:** `uefi` `0.42.0` was released on 2026-12-06 and published on [crates.io](https://crates.io/crates/uefi) on 2026-12-07. The [uefi-rs repository](https://github.com/rust-osdev/uefi-rs) has 1,687 stars, over 3.38 million total downloads, and commits through 2026-12-22. Source files use the dual `MIT OR Apache-2.0` licence.
- **Maturity and breaking changes:** The crate is still pre-1.0 and ships regular breaking updates (`0.37.0` on 2026-03-23 through `0.42.0` on 2026-12-06). Its minimum supported Rust version (MSRV) is Rust 1.95. In `0.41.0` (2026-09-21), the maintainers completed a soundness audit of the safe wrappers ([CHANGELOG.md](https://github.com/rust-osdev/uefi-rs/blob/main/uefi/CHANGELOG.md)). That audit fixed cases where Rust trusted firmware pointers, lengths, or boolean values.
- **Block I/O:** Block I/O means reading and writing raw disk sectors instead of files. `uefi::proto::media::block` exposes `BlockIO` (synchronous sector access) and `BlockIO2` (asynchronous sector access, added late 2025). `uefi::proto::media::disk` adds byte-level disk reads, and `uefi::proto::media::partition` exposes GPT (GUID Partition Table) entries. Since `0.41.0`, `BlockIO::read_blocks` takes `&mut self` because firmware can update internal media fields during a read.
- **File loading:** `uefi::proto::media::fs` (`SimpleFileSystem`) and `uefi::proto::media::file` read files on FAT partitions such as the EFI System Partition. `uefi::boot::load_image` and `start_image` load UEFI executables. For a btrfs partition, a boot loader reads raw blocks through `BlockIO` or `DiskIo`, because UEFI firmware does not understand btrfs.
- **Memory maps and allocation:** `uefi::boot::allocate_pages`, `allocate_pool`, and `memory_map` wrap UEFI memory management. Optional features (`alloc`, `global_allocator`, `panic_handler`, and `logger`) let a loader use `Vec` and `String` while boot services are active.
- **ExitBootServices:** `ExitBootServices` is the UEFI call where the boot loader takes control of the hardware away from firmware. `uefi::boot::exit_boot_services` fetches the final memory map, retries once if the map key changes, and returns an owned `MemoryMapOwned` ([boot.rs](https://github.com/rust-osdev/uefi-rs/blob/main/uefi/src/boot.rs)). In `0.42.0` (2026-12-06), its internal scratch buffer grew from 8 to 32 extra map entries, matching Linux's EFI stub.
- **Jumping to a non-UEFI kernel:** `uefi` stops at `ExitBootServices` and UEFI runtime services (`uefi::runtime`). It does not build x86-64 page tables, descriptor tables, or a Windows kernel startup block. You write those in Rust with `core::arch::asm!` and hardware crates like `x86_64`, the same way Quibble builds its own trampoline.

### Other Rust UEFI boot loaders to study

- **[rust-osdev/bootloader](https://github.com/rust-osdev/bootloader)** (1,717 stars, Apache-2.0, pushed 2026-12-17): Uses `uefi 0.41.0` and `x86_64 0.15.2`. It is the clearest reference for exiting boot services, building 64-bit page tables, and jumping to a non-UEFI kernel.
- **[nix-community/lanzaboote](https://github.com/nix-community/lanzaboote)** (1,980 stars, GPL-3.0, pushed 2026-12-22): A NixOS UEFI stub using `uefi` with `alloc`, `global_allocator`, `panic_handler`, and `logger`. Useful for UEFI Secure Boot, TPM (Trusted Platform Module) measurement, and PE (Portable Executable) loading.
- **[redox-os/bootloader](https://github.com/redox-os/bootloader)** (60 stars, MIT, pushed 2026-12-26): Reads a custom filesystem (`RedoxFS`) over UEFI block I/O and starts a non-UEFI kernel.
- **[r-efi/r-efi](https://github.com/r-efi/r-efi)** (135 stars, pushed 2026-12-18): Minimal raw UEFI specification constants and types, with no safe wrappers. Better ignored unless you want to avoid `uefi-rs` completely.

## 2. btrfs in Rust

**Answer:** Several active Rust crates parse btrfs on disk in late 2026, including `lambutter` for `no_std` UEFI loaders, but none yet covers every feature without `std`.

### Key btrfs terms

- **Superblock:** The fixed header at byte offset 65536 that holds the volume UUID, checksum algorithm, and root tree pointers.
- **Chunk tree:** The table that maps btrfs logical addresses to physical byte offsets on one or more disks.
- **B-tree:** A balanced tree of fixed-size metadata blocks (usually 16 KiB) storing inodes, directories, and extent maps.
- **Extent:** A contiguous run of bytes on disk holding file data (inline, regular, compressed, or sparse hole).
- **Checksum and compression terms:** CRC32C, xxHash64, SHA-256, and BLAKE2b are the four btrfs checksum algorithms. zlib, LZO, and zstd are its three compression formats.
- **`no_std`:** Rust code that runs without an operating system standard library, which UEFI boot loaders and kernel drivers require.

### Existing Rust btrfs crates (checked 2026-12-26)

| Crate | Version and date | Licence | `no_std` | Format coverage | Compression | Checksums | Maintained |
| --- | --- | --- | --- | --- | --- | --- | --- |
| [lambutter](https://github.com/lamco-admin/lambutter) | `0.6.0` (2026-12-23) | `MIT OR Apache-2.0` | Yes (with `alloc`) | Read-only: superblock, chunk tree, B-trees, extents, subvolumes, SINGLE/DUP/RAID1/1C3/1C4 | zlib, LZO, zstd | CRC32C only (metadata only, not file data) | Yes (created 2026-04-28, 0 stars, 506 downloads) |
| [btrfs-disk](https://github.com/rustutils/btrfsutils) | `0.13.0` (2026-05-14; repo 2026-11-24) | `MIT OR Apache-2.0` (CLI is `GPL-2.0-only`) | No (`std`, uses `bindgen`) | Read/write structures: superblock, chunk tree, B-trees, extents; `btrfs-fs` adds file reading and `btrfs-transaction` adds writes | zlib, LZO, zstd (in `btrfs-fs`) | CRC32C, xxHash64, SHA-256, BLAKE2b | Yes (17 stars, 28,673 downloads) |
| [btrfs-diskformat](https://github.com/GodTamIt/btrfs-diskformat) | `0.5.1` (2025-05-30; repo 2026-11-13) | `BSD-2-Clause` | Yes (default, optional `alloc`) | Zero-copy struct layouts for superblock, chunks, B-tree headers, extents; no traversal or reader logic | None | None | Yes (25 stars, 6,808 downloads) |
| [btrfs-no-std](https://github.com/kennystrawnmusic/btrfs-no-std) | `0.2.1` (2022-02-13) | `BSD-2-Clause` | Yes | Old fork of `btrfs-diskformat`; obsolete now that upstream is `no_std` | None | None | No (last push 2022-08-04) |
| [atlas-btrfs](https://github.com/05Narwhal/atlas-btrfs) | `26.2.0-a` (2026-12-24) | `MPL-2.0` | No (`std`) | Read/write volumes, copy-on-write transactions, subvolumes, inline/regular/sparse extents | zlib, LZO, zstd (read and write) | CRC32C, xxHash64, SHA-256, BLAKE2b | Yes (created 2026-11-25, 0 stars, 40 downloads) |
| [rust-fs-btrfs](https://github.com/antimatter-studios/rust-fs-btrfs) | `0.13.0` (2026-12-23) | `MIT` | No (`std`, exposes C ABI) | Read/write files, subvolumes, snapshots, extended attributes, balance | zlib, LZO, zstd | CRC32C, xxHash64, SHA-256, BLAKE2b | Yes (created 2026-08-24, 1 star, 4,249 downloads) |
| [btrfs-core](https://github.com/SecurityRonin/btrfs-forensic) | `0.2.0` (2026-11-09) | `Apache-2.0` | No (`std`) | Read-only forensic reader: superblock, chunk tree, B-trees, extents, backup roots | zlib, LZO, zstd | CRC32C (other hashes unverified) | Yes (created 2026-07-16, 1 star, 5,981 downloads) |
| [ferrosys](https://github.com/gregordinary/ferrosys) | `0.10.1` (2026-12-24) | `MIT OR Apache-2.0` | No (`std`) | Multi-filesystem image formatter and reader including btrfs | Unverified | Unverified | Yes (4 stars, 12,737 downloads) |

### Important caveats

- **`lambutter` skips file-data checksums:** Its [README](https://github.com/lamco-admin/lambutter/blob/main/README.md) warns that a flipped byte inside a file reads back without error. It verifies CRC32C only on metadata blocks and refuses xxHash, SHA-256, BLAKE2b, RAID0/5/6/10, and dirty log trees. It uses `#![deny(unsafe_code)]`, which is attractive for a boot loader.
- **Low real-world mileage on 2026 crates:** `lambutter`, `atlas-btrfs`, `rust-fs-btrfs`, and `btrfs-core` were all created in 2026 and have 0 or 1 GitHub star. Their correctness on real Windows-written btrfs images is unverified until tested against our own lab images.

## 3. Windows drivers in Rust

**Answer:** `microsoft/windows-drivers-rs` can build a WDM filesystem driver today via raw `wdk-sys` bindings (`ntifs.h` is bound), but it lacks safe wrappers, SEH, and Linux builds.

### Key Windows driver terms

- **WDK (Windows Driver Kit):** Microsoft's headers, libraries, and signing tools for building kernel drivers.
- **WDM (Windows Driver Model):** The low-level Windows kernel driver interface. Native Windows filesystem drivers use WDM plus the Installable File System (IFS) headers (`ntifs.h`), not KMDF or UMDF.
- **KMDF / UMDF:** Kernel-Mode and User-Mode Driver Frameworks for hardware devices, not native bootable filesystems.
- **IRP (I/O Request Packet):** The kernel message Windows sends to a driver for every file open (`IRP_MJ_CREATE`), read, write, or volume mount (`IRP_MJ_FILE_SYSTEM_CONTROL`).
- **FsRtl (File System Run-Time Library):** Kernel helpers in `ntoskrnl.exe` for byte-range locks, name matching, notify lists, and file tunneling.
- **Cache Manager (`Cc*`):** The Windows subsystem that caches file pages in RAM for filesystem drivers.
- **FFI (Foreign Function Interface):** Calling C functions and structs from Rust. `bindgen` generates FFI bindings from C headers.
- **SEH (Structured Exception Handling):** MSVC's `__try` and `__except` blocks for catching kernel exceptions.

### State of `microsoft/windows-drivers-rs` in late 2026

- **Releases and status:** The [windows-drivers-rs repository](https://github.com/microsoft/windows-drivers-rs) (1,962 stars, Apache-2.0 / MIT OR Apache-2.0, pushed 2026-12-24) released `wdk 0.5.0`, `wdk-sys 0.5.2`, `wdk-build 0.6.0`, `wdk-alloc 0.4.2`, `wdk-panic 0.5.0`, and `cargo-wdk 0.2.0` on 2026-10-26. Its [README](https://github.com/microsoft/windows-drivers-rs/blob/main/README.md) still marks the project as early-stage and not yet recommended for production.
- **WDM and `ntifs.h` support:** `wdk-build` supports `DriverConfig::Wdm` alongside `Kmdf` and `Umdf`. In [crates/wdk-build/src/lib.rs](https://github.com/microsoft/windows-drivers-rs/blob/main/crates/wdk-build/src/lib.rs) (lines 835 to 842), the `Base` header set for WDM and KMDF already includes `ntifs.h`, `ntddk.h`, and `ntstrsafe.h`. Enabling the `storage` feature adds `mountdev.h` and `mountmgr.h`. This exposes raw FFI bindings for `IRP_MJ_CREATE`, `FsRtl*`, `Cc*`, and `IoRegisterFileSystem` through `wdk_sys`.

### Existing Rust filesystem drivers for Windows

- **[jungamer-64/ext4-win](https://github.com/jungamer-64/ext4-win)** (created 2026-06-15, pushed 2026-12-26, Apache-2.0, 1 star): A real native read-write ext4 kernel filesystem driver in Rust. Its `ext4-driver` crate sets `driver-type = "WDM"` and depends on `wdk`, `wdk-sys`, `wdk-alloc`, and `wdk-build`. It keeps filesystem logic in a portable `no_std` Rust crate (`ext4-core`). Twelve small C files (`native/*.c`, built via `cc`) handle the kernel boundary.
- **[SubconsciousCompute/poc-windows-rust-filter](https://github.com/SubconsciousCompute/poc-windows-rust-filter)** (54 stars, last push 2023-11-17) and **[fsfilter-rs](https://github.com/SubconsciousCompute/fsfilter-rs)** (46 stars, last push 2023-04-20): Older proof-of-concept filesystem minifilters, not full filesystem drivers.
- **[winfsp](https://crates.io/crates/winfsp):** Rust bindings for WinFsp, which runs filesystems in user mode (like Linux FUSE). It cannot boot Windows.

### What a Rust filesystem driver needs that `windows-drivers-rs` lacks

- **Structured Exception Handling (`__try` / `__except`):** Windows Cache Manager routines (`CcInitializeCacheMap`, `CcCopyRead`, `CcCopyWrite`, `CcPinData`) and user-pointer probes (`ProbeForRead`) raise kernel exceptions that a filesystem driver must catch. Rust has no native SEH syntax. `ext4-win` solves this with small C shims such as [native/cache_initialization.h](https://github.com/jungamer-64/ext4-win/blob/main/crates/ext4-driver/native/cache_initialization.h).
- **C macros and inline helpers in `ntifs.h`:** `bindgen` cannot translate preprocessor macros such as `IoGetCurrentIrpStackLocation`, `IoSkipCurrentIrpStackLocation`, `FsRtlEnterFileSystem`, and `FlagOn`. [wdk-sys/src/macros.rs](https://github.com/microsoft/windows-drivers-rs/blob/main/crates/wdk-sys/src/macros.rs) only wraps WDF table calls (`call_unsafe_wdf_function_binding!`). A WDM filesystem driver must rewrite those helpers in Rust or wrap them in C.
- **Safe abstractions:** The `wdk` crate only has `fmt`, `print`, and `wdf` modules ([crates/wdk/src](https://github.com/microsoft/windows-drivers-rs/tree/main/crates/wdk/src)). It has no safe wrappers for IRPs, `FAST_IO_DISPATCH`, `FSRTL_ADVANCED_FCB_HEADER`, `ERESOURCE` locks, Cache Manager callbacks, or volume mounting (`IRP_MN_MOUNT_VOLUME`).
- **Minifilter headers (`fltkernel.h`):** Still not merged as of 2026-12-26 ([PR #337](https://github.com/microsoft/windows-drivers-rs/pull/337), [issue #514](https://github.com/microsoft/windows-drivers-rs/issues/514), [PR #654](https://github.com/microsoft/windows-drivers-rs/pull/654), [PR #761](https://github.com/microsoft/windows-drivers-rs/pull/761)). A native filesystem driver uses `ntifs.h` rather than `fltkernel.h`, so this only blocks minifilters.
- **IRQL enforcement:** Windows enforces Interrupt Request Level (IRQL) rules on every kernel call. Rust does not check IRQL at compile time, unlike MSVC's SAL (Source-code Annotation Language) annotations.

### Building on Linux vs Windows

`windows-drivers-rs` only supports building on Windows with an installed WDK or Enterprise WDK (eWDK). `wdk-build` searches Windows `WDKContentRoot` paths, runs `libclang` over MSVC headers, and links WDK import libraries. `cargo-wdk` invokes Windows tools such as `inf2cat`, `infverif`, and `signtool`. `ext4-win` runs portable unit tests on Linux, but builds its `.sys` driver strictly on Windows runners ([DEVELOPMENT.md](https://github.com/jungamer-64/ext4-win/blob/main/DEVELOPMENT.md)). Whether a custom Linux cross-compile setup using extracted WDK files can build a `wdk-sys` WDM driver is unverified and unsupported.

**Without `wdk-sys`, Linux works.** Our C driver is already built on Linux. On 2026-12-30, a Rust library for the target `x86_64-pc-windows-gnu`, with `panic=abort`, linked into that `btrfs.sys`. Windows starts with it, see `tests/core-checks`.

## 4. Zig as an alternative

**Answer:** Zig (`0.17.1`, 2026-11-02) builds UEFI loaders cleanly from Linux, but it is weak for Windows kernel drivers because it lacks WDK tooling and header translation.

### UEFI support in Zig

- **Releases:** Zig shipped `0.16.0` on 2026-04-13, `0.17.0` on 2026-10-01, and `0.17.1` on 2026-11-02 ([ziglang.org/download/index.json](https://ziglang.org/download/index.json)). It remains pre-1.0 with breaking changes across minor releases.
- **Built-in UEFI library:** Zig compiles PE/COFF (Portable Executable) UEFI binaries (`x86_64-uefi-msvc`) from Linux out of the box. Its standard library ([lib/std/os/uefi](https://github.com/ziglang/zig/tree/master/lib/std/os/uefi)) provides `SystemTable`, `BootServices`, `RuntimeServices`, `pool_allocator`, `DevicePath`, and 23 protocol definitions including `block_io.zig`, `simple_file_system.zig`, `file.zig`, `loaded_image.zig`, and `graphics_output.zig`.
- **Trade-offs vs Rust:** Zig's UEFI bindings are thin wrappers over raw structs rather than borrow-checked safe APIs, and UEFI API rework remains open ([ziglang/zig#9382](https://github.com/ziglang/zig/issues/9382), updated 2026-04-21). No public Zig btrfs reader library was found on GitHub (private ones are unverified). You would write the entire btrfs parser from scratch.

### Windows kernel driver support in Zig

- **No official WDK ecosystem:** Unlike Microsoft's `windows-drivers-rs`, Zig has no official WDK crates, packaging tool, or driver samples.
- **Fragile WDK header import:** Community projects are small experiments such as [SoraTenshi/zig-wdk-example](https://github.com/SoraTenshi/zig-wdk-example) (10 stars, last push 2024-09-11). Importing `ntddk.h` or `ntifs.h` with `@cImport` hits `translate-c` limits on MSVC macros, bitfields, and annotations.
- **Same SEH gap:** Zig also lacks MSVC `__try` / `__except`, so a Zig filesystem driver would still require C shims and a Windows WDK environment. No public Zig Windows filesystem driver was found (private ones unverified).

## 5. Rattle

**Answer:** Rattle (2026-12-17) reads disk images via Linux syscalls and proves parsers in AnTT without Lean, but bootstrapping takes 4-6 hours and 32 GiB RAM.

### Key Rattle terms

- **AnTT:** Anthropic's dependent type theory and proof assistant, written in Rust, where Rattle contracts and proofs live.
- **Contract:** A mathematical `requires` (precondition) or `ensures` (postcondition) attached to a function.
- **MIR (Mid-level Intermediate Representation):** The compiler's internal program form. Rattle proves that compiled x86-64 machine bytes match MIR.
- **System call (syscall):** A direct call into the Linux kernel, such as `openat` or `pread64`.
- **Lean:** An external proof assistant used only by the optional x86 processor simulator in `x86-model/`, not by Rattle itself.
- **Bazel / Bazelisk:** The build tool that compiles and verifies Rattle crates.

### Overview and trust boundaries

Anthropic released [anthropics/rattle](https://github.com/anthropics/rattle) on 2026-12-17 under the Apache-2.0 licence (33,488 stars). Both [README.md](https://github.com/anthropics/rattle/blob/main/README.md) and [rattle/docs/THREAT_MODEL.md](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) state that Rattle is an unmaintained, unaudited research preview. It targets only x86-64 Linux. It assumes an x86-64-v3 CPU with AVX2 (a 256-bit vector instruction set) and Linux 6.18 syscall rules.

Rattle proves that a verified binary has no undefined behaviour and satisfies `main`'s contract down to the x86-64 bytes. However, the source-to-MIR front end, AnTT's kernel, the x86/Linux formal model, and the bootstrapped `rattle` executable itself remain in the trusted base (`THREAT_MODEL.md`). A verified program can still abort on stack or heap exhaustion.

### Opening and reading a disk image through Linux syscalls

Yes. Rattle does not link glibc (the GNU C standard library); its standard library calls Linux directly. [rattle/library/std/src/intrinsics.rt](https://github.com/anthropics/rattle/blob/main/rattle/library/std/src/intrinsics.rt) exposes `openat`, `read`, `pread64`, `lseek`, `fstat`, `close`, and 17 other syscalls.

In [rattle/library/std/src/fs/logged.rt](https://github.com/anthropics/rattle/blob/main/rattle/library/std/src/fs/logged.rt) and [calls.rt](https://github.com/anthropics/rattle/blob/main/rattle/library/std/src/fs/file/calls.rt), `File` and the `Logged` trait let verified programs open and read files while recording every syscall in a ghost log (`io.log`). Two limits matter for a disk checker:

- **No `mmap`:** [rattle/docs/GUIDE.md](https://github.com/anthropics/rattle/blob/main/rattle/docs/GUIDE.md) states that `os::linux` lacks `mmap` (memory-mapped files) and `io_uring` (async Linux I/O). The checker must read fixed offsets using `pread64` or `lseek` plus `read`.
- **I/O contracts describe syscalls, not disk physics:** `THREAT_MODEL.md` notes that I/O contracts constrain what syscalls the binary makes and what exit code it returns for the bytes Linux handed back. Also, a program doing I/O cannot be marked `#[total]` because a syscall can block forever.

### How contracts on parsers are written

The [zlib example](https://github.com/anthropics/rattle/blob/main/rattle/examples/zlib/README.md) shows the standard pattern for verified parsers:

1. **Pure specification twin:** Contracts cannot call Rattle functions directly yet. You write a pure parser specification in AnTT under `specs/` (for example, `stream` and `decode : List N -> Option (List N)` in [format/specs/Zlib.antt](https://github.com/anthropics/rattle/blob/main/rattle/examples/zlib/format/specs/Zlib.antt)).
2. **Executable parser tied to the twin:** The Rattle parser in [format/src/zlib.rt](https://github.com/anthropics/rattle/blob/main/rattle/examples/zlib/format/src/zlib.rt) declares `ensures { result = twin.decode stream.now }`. Any disagreement between the Rust-like code and the AnTT twin fails the build.
3. **Arithmetic and bounds proofs:** Rattle inserts no runtime overflow or bounds checks. Every `+`, `-`, `*`, shift, cast, and slice index `buf[i]` generates a proof goal. Simple goals are solved automatically by tactics (`grind_qf` or `auto`); loops need invariants in `proofs/Invariants.antt`.
4. **CLI contract:** In [compress/src/main.rt](https://github.com/anthropics/rattle/blob/main/rattle/examples/zlib/compress/src/main.rt) and [cli/src/lib.rt](https://github.com/anthropics/rattle/blob/main/rattle/examples/zlib/cli/src/lib.rt), `main` attaches `always io` and `ensures io` clauses over `io.log`. Those clauses prove that exit code 0 means the input bytes matched the pure specification.

### Sketch and difficulty of a proven btrfs superblock and chunk-tree reader

A small Rattle checker would split into three layers:

- **Specification (`specs/` in AnTT):** Write pure byte decoders for the 4096-byte superblock at offset 65536 (magic `_BHRfS_M`, `nodesize`, `sys_chunk_array_size`, `chunk_root`). Add pure CRC32C over bytes `[32..4096]` and pure chunk-map lookup over `sys_chunk_array` and chunk-tree leaves.
- **Implementation (`src/` in Rattle):** Write a `#![never_panics]` crate that opens the image and reads 4096 bytes at offset 65536 with `pread64`. Verify the superblock and CRC32C, parse `sys_chunk_array` to locate `chunk_root`, and check the chunk-tree root header. Exit 0 on valid, 2 on corrupt, or 1 on I/O error.
- **Proofs (`proofs/` in AnTT):** Loop invariants for CRC32C, for stepping through variable-length `sys_chunk_array` items (proving the cursor never exceeds `sys_chunk_array_size <= 2048`), and for scanning chunk-tree items inside a `nodesize` block.

**Estimated difficulty (unverified by an actual build):**

- **Superblock + CRC32C + `sys_chunk_array`:** Moderate. Rattle has no `#[repr(packed)]` (`GUIDE.md`), so every integer field is decoded from explicit byte offsets with bounds proofs. The scope is smaller than `examples/zlib/format` and realistic as a first milestone.
- **Full multi-level chunk-tree B-tree + all four hashes:** Hard. Proving termination and invariants over arbitrary B-tree heights, plus proving SHA-256, BLAKE2b, and xxHash64, is a large proof-engineering job. `GUIDE.md` also warns that some valid safe code hits unsupported proof generation or AnTT step limits.

### Build requirements

From [rattle/README.md](https://github.com/anthropics/rattle/blob/main/rattle/README.md), [antt/README.md](https://github.com/anthropics/rattle/blob/main/antt/README.md), and [x86-model/README.md](https://github.com/anthropics/rattle/blob/main/x86-model/README.md):

- **Bazel:** Required via Bazelisk installed as `bazel`.
- **Lean:** **Not required** to build Rattle or verify Rattle programs. AnTT is built with Cargo and `rustup` (Rust 1.99 nightly pinned in `antt/rust-toolchain.toml`, target `x86_64-unknown-linux-musl`, taking ~15 minutes and 9 GiB RAM). Lean (`elan`) is only needed for the separate executable x86 simulator in `x86-model/`.
- **Bootstrapping `rattle` from source (`./bootstrap.sh`):** Needs x86-64 Linux with AVX2, `gcc`, Bash >= 4.4, GNU coreutils >= 8.31, `rustup`, and network access. Allow **32 GiB RAM** and **4 to 6 hours on 12 cores** (~45 minutes to rebuild after edits).
- **Building your own Rattle crate after bootstrap:** **16 GiB RAM** and **~10 GB disk**. The first logic and standard-library check takes ~5 minutes on 12 cores.
- **Running Rattle's full test suite:** **32 GiB RAM**, **100 GB disk**, and ~135 minutes on 12 cores.

## Recommendations

### 1. UEFI boot loader

**Use Rust with `uefi` (`0.42.0`) and `x86_64`.** Pin the `uefi` crate version so pre-1.0 updates do not break the build. Study `rust-osdev/bootloader` for the post-`ExitBootServices` page-table handoff and `lanzaboote` for Secure Boot.

For reading btrfs inside the loader, **start by evaluating `lambutter` (`0.6.0`, `MIT OR Apache-2.0`, `no_std`)** instead of writing every struct from scratch. You can also reuse `btrfs-diskformat` (`0.5.1`, `BSD-2-Clause`, `no_std`) for raw layouts. Because `lambutter` does not verify file-data checksums and is very new, audit its code and add data-extent CRC32C verification before booting Windows with it. Both licences are compatible with the LGPL-3.0 copyleft licence inherited from porting Quibble.

### 2. Windows kernel filesystem driver

**Use Rust with `microsoft/windows-drivers-rs` (`DriverConfig::Wdm`) plus a thin C shim layer.** `wdk-sys` needs a Windows VM with the WDK/eWDK. A Rust core behind our C code doesn't, as [section 3](#building-on-linux-vs-windows) says, so we chose that. Both follow the architecture proven by `jungamer-64/ext4-win`:

- Keep all btrfs parsing, tree logic, compression, and transaction code in a portable `no_std` Rust core crate tested on Linux against `btrfs-progs`. Share the read-only core with the UEFI boot loader.
- Use `wdk-sys`, `wdk-alloc`, and `wdk-build` for the WDM driver skeleton.
- Put SEH-guarded Cache Manager calls (`Cc*`), user-buffer probes, and `ntifs.h` macros in small C files compiled with `cc`.

Do not switch the driver to Zig.

### 3. Proven btrfs image checker

**Keep Rattle as an optional Linux-side checker, and scope version 1 tightly.** Target only the superblock, CRC32C checksum, `sys_chunk_array`, and a single-leaf chunk tree first. Confirm the host has 32 GiB of RAM before bootstrapping Rattle, and expect a 4 to 6 hour one-time build. Because Rattle is an unmaintained, unaudited preview, always run `btrfs check` alongside it as the primary validation gate.
