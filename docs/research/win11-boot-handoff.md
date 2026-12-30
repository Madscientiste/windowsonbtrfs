# Windows 11 boot handoff: what a winload replacement must change

Written on 2026-12-26, for a [boot loader of our own in Rust](../roadmap.md#bigger-projects). Research only: no VM was run.

Quibble was read at commit `7402412` (2024-06-23), the latest on its default branch.
Line numbers below refer to that commit.

## 1. The story

**What winload does.** `winload.efi` is the Windows OS loader. It runs as a UEFI program,
which means the firmware still owns the machine. It reads the kernel (`ntoskrnl.exe`), the
HAL (`hal.dll`, the hardware layer) and every boot driver from disk. It reads the SYSTEM
registry hive, the code pages (NLS files) and the API set schema (a table that maps
names like `ext-ms-win-ntos-tm-l1-1-0.dll` to real files). It builds page tables, a GDT
and IDT (the CPU's segment and interrupt tables) and a kernel stack.

**The loader block.** All of this is described to the kernel in one structure, the
`LOADER_PARAMETER_BLOCK`. It points to a second, much larger structure, the
`LOADER_PARAMETER_EXTENSION`. Both hold lists (loaded images, memory descriptors, boot
drivers) and hundreds of fields. Winload then calls `ExitBootServices`, switches to the
new page tables and jumps to the kernel entry point `KiSystemStartup` with a pointer to
the block.

**Why a new build breaks a loader.** These structures are private. Microsoft changes
them in almost every release. A field is added in the middle, so every field after it
moves. A list head is added that the kernel walks, so a zero there crashes. The kernel
also starts to expect new work from the loader, such as patching call sites or
reserving memory. A third-party loader must copy each change exactly. If it does not,
the kernel reads the wrong bytes and usually dies before it can show a blue screen.

Quibble picks the layout from the kernel's version and build number. For every build
from 19043 on it uses its Windows 10 21H1 layout. Windows 11 still reports version 10.0,
so Quibble treats all Windows 11 builds as Windows 10 21H1
([boot.cpp:425-427](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L425-L427)).
Quibble's `win.h` already defines the Windows 11 21H2 and 22H2 extension layouts, but
nothing in `boot.cpp` uses them.

**Two open pull requests already do most of this work.** Both are upstream, open and
not yet merged:

- **[PR #143](https://github.com/maharmstone/quibble/pull/143):** sets up the Hyper-V
  hypercall page. Needed under any hypervisor that offers the Hyper-V interface, Windows
  10 included. The author, Mark Harmstone, replied "This looks reasonable".
- **[PR #144](https://github.com/maharmstone/quibble/pull/144):** boots Windows 11 24H2
  (26100.4652) to the desktop in VMware. Its author checked each change against a dump of
  the loader block that the real winload built. Both PRs say they were written with
  Claude Code.

A third source is the fork
[testednation/quibblekibble](https://github.com/testednation/quibblekibble) (created
2026-11-30, LGPL-3.0). It claims Windows 11 and Server 2025 support. Its code is less
careful: it changes `MEMORY_ALLOCATION_DESCRIPTOR` for every build, Windows 10 included,
and some of its constants disagree with the SDK. This report treats it as a hint only.

## 2. The differences, build by build

**Sources and how sure each row is.** "Vergilius" means the
[Vergilius Project](https://www.vergiliusproject.com/kernels/x64), which prints layouts
from Microsoft's public debug symbols. Those are facts about the kernel's view, so rows
from it are **sure**. "PR #144" rows come from a debugger session against a real boot,
so they are **likely**. Rows from quibblekibble alone are **unverified**.

Builds: 19045 is Windows 10 22H2. 22000 is Windows 11 21H2, 22621 is 22H2, 22631 is 23H2,
26100 is 24H2, 26200 is 25H2. The offsets are for x64.

### 2.1 Structure layouts

| # | What changed | 19045 | 22000 | 22621 / 22631 | 26100 | 26200 | Source | Sure? |
|---|---|---|---|---|---|---|---|---|
| 1 | `LOADER_PARAMETER_BLOCK` size | 0x160 | 0x170 | 0x170 | 0x170 | 0x170 | Vergilius [10 22H2](https://www.vergiliusproject.com/kernels/x64/windows-10/22h2/_LOADER_PARAMETER_BLOCK), [11 21H2](https://www.vergiliusproject.com/kernels/x64/windows-11/21h2/_LOADER_PARAMETER_BLOCK) | Sure |
| 2 | New field `MemoryDescriptorTree` (`RTL_RB_TREE`, a red-black tree) at 0x160 | absent | added | same | same | same | Vergilius, same pages | Sure |
| 3 | `MEMORY_ALLOCATION_DESCRIPTOR` size. `ListEntry` becomes a union with `RTL_BALANCED_NODE` (0x18 bytes). `MemoryType` moves 0x10 to 0x18, `BasePage` 0x18 to 0x20, `PageCount` 0x20 to 0x28 | 0x28 | 0x30 | 0x30 | 0x30 | 0x30 | Vergilius [10](https://www.vergiliusproject.com/kernels/x64/windows-10/22h2/_MEMORY_ALLOCATION_DESCRIPTOR), [11](https://www.vergiliusproject.com/kernels/x64/windows-11/21h2/_MEMORY_ALLOCATION_DESCRIPTOR) | Sure |
| 4 | `LOADER_PARAMETER_EXTENSION` size | 0xe38 | 0xed8 | 0xf20 | 0x1120 | 0x1130 | Vergilius [10 22H2](https://www.vergiliusproject.com/kernels/x64/windows-10/22h2/_LOADER_PARAMETER_EXTENSION), [11 21H2](https://www.vergiliusproject.com/kernels/x64/windows-11/21h2/_LOADER_PARAMETER_EXTENSION), [22H2](https://www.vergiliusproject.com/kernels/x64/windows-11/22h2/_LOADER_PARAMETER_EXTENSION), [24H2](https://www.vergiliusproject.com/kernels/x64/windows-11/24h2/_LOADER_PARAMETER_EXTENSION), [25H2](https://www.vergiliusproject.com/kernels/x64/windows-11/25h2/_LOADER_PARAMETER_EXTENSION) | Sure |
| 5 | Two new list heads `PrmUpdateModuleList` (0xa28) and `PrmFirmwareModuleList` (0xa38), after `HalExtensionModuleList`. Every later field moves by +0x20. Examples: `InternalBootFlags` 0xa40 to 0xa60, `ApiSetSchema` 0xa80 to 0xaa0, `KdDebugDevice` 0xad0 to 0xaf0, `CodeIntegrityData` 0xb38 to 0xb58, `HypercallCodeVa` 0xb68 to 0xb88, `MajorRelease` 0xb88 to 0xba8 | absent | added | same | same | same | Vergilius, 10 22H2 against 11 21H2 | Sure |
| 6 | `MiniExecutive.CodeSize` widens from ULONG to ULONGLONG | ULONG | ULONGLONG | same | same | same | Vergilius | Sure |
| 7 | Fields appended at the end: `EtwBootConfig` (0xe58), `FwRamdiskInfo`, `IpmiHwContext`, three CET shadow stack fields (CET is Intel's control-flow protection), `MirroringData`, `Luid`, `InstalledMemory`, `HotPatchList` (0xec8) | absent | added | same | same | same | Vergilius 11 21H2 | Sure |
| 8 | Appended: `BSPMicrocodeData` (0xed8), `CimfsInformation` (0xee8), `HalSoftRebootDatabase` (0xf08), `KasanEnabled` bit (0xf10), `PerformanceDataFrequency` (0xf18) | absent | absent | added | same | same | Vergilius 11 22H2 | Sure |
| 9 | 22621 and 22631 have the same extension layout | | | identical | | | Vergilius [23H2](https://www.vergiliusproject.com/kernels/x64/windows-11/23h2/_LOADER_PARAMETER_EXTENSION) | Sure |
| 10 | `RetpolineReserveSize` (0xdac) is renamed `KernelScpReserveSize`. Same offset | Retpoline | Retpoline | Retpoline | KernelScp | KernelScp | Vergilius 24H2 | Sure |
| 11 | 4 bytes of padding at 0xf14 become `KernelLargeStackSize` | padding | padding | padding | added | same | Vergilius 24H2 | Sure |
| 12 | Appended from 0xf20 to 0x1120: `DriverProxyReserveSize`, `FunctionOverrideCapabilityMask`, `FunctionOverrideOptinCapabilities`, `PrmFwHandlerTable`, `InitialSystemPowerState`, `MicrocodeRecord`, `OslRamdiskInfo`, `CompositefsInformation`, `FeatureConfigurationInformation2`, `PageTableLog[10]`, `EntropyAccumulatorConfig` (0x1118) | absent | absent | absent | added | same | Vergilius 24H2 | Sure |
| 13 | `ResumePages` (0x110) becomes `Reserved1`. `BootFlags` gains bits such as `DbgSystemHiveReplace` and `DbgUseCachedBcd` | | | | changed | same | Vergilius 24H2 | Sure |
| 14 | Appended `BootAppSvnInfo` at 0x1120 | absent | absent | absent | absent | added | Vergilius 25H2 | Sure |
| 15 | `LOADER_PARAMETER_CI_EXTENSION` (code integrity data that winload hands to `ci.dll`) grows from 0x50 to 0x78, and to 0x90 from 26100.8521 | 0x50 | 0x50 | 0x50 | 0x78 or 0x90 | | Vergilius [22H2](https://www.vergiliusproject.com/kernels/x64/windows-11/22h2/_LOADER_PARAMETER_CI_EXTENSION), [24H2](https://www.vergiliusproject.com/kernels/x64/windows-11/24h2/_LOADER_PARAMETER_CI_EXTENSION) | Sure |
| 16 | `KLDR_DATA_TABLE_ENTRY` (one entry per loaded image) keeps size 0xa0. Only bit fields (`Frozen`, `HotPatch`) and a union at 0x90 (`NtDataTableEntry`) appear | 0xa0 | 0xa0 | 0xa0 | 0xa0 | 0xa0 | Vergilius [11 21H2](https://www.vergiliusproject.com/kernels/x64/windows-11/21h2/_KLDR_DATA_TABLE_ENTRY) | Sure |
| 17 | `LOADER_PERFORMANCE_DATA` (0x60), `BOOT_ENTROPY_LDR_RESULT` (0x868), `LOADER_PARAMETER_HYPERVISOR_EXTENSION` (0x40) do not change | same | same | same | same | | Vergilius | Sure |
| 18 | `BOOT_DRIVER_LIST_ENTRY` | | | | | | Not on Vergilius. Not compared | Unknown |

The kernel reads every field above at a fixed offset. A loader that writes the Windows 10
layout puts each field after 0xa28 in the wrong place on every Windows 11 build.

### 2.2 New work the kernel expects from the loader

| # | What | Builds | Source | Sure? |
|---|---|---|---|---|
| 19 | Every image must start on a 64 KB boundary. Otherwise `MiInitializeDriverPtes` bugchecks `MEMORY_MANAGEMENT` (0x1a, parameter 0x1019). PR #144 applies it from 22000 and leaves a page of gap after each image | 22000 on (seen on 26100) | PR #144 body and diff | Likely |
| 20 | The PCR (per-CPU kernel data) needs 14 pages (0xd080 bytes) on 26100, against 12 (0xb080) on 2004. PR #144 uses 14 from 22000 | seen on 26100 | PR #144 diff, `win.h` | Likely |
| 21 | Memory descriptors are still passed on `MemoryDescriptorListHead`, at the new 0x30 size. The kernel builds `MemoryDescriptorTree` itself | 22000 on | PR #144 body | Likely |
| 22 | `HotPatchList`, `PrmUpdateModuleList` and `PrmFirmwareModuleList` must be empty, valid list heads. `MiCreateBootDriverHotPatchLinkage` faults on a NULL `Flink` | 22000 on | PR #144 diff comment | Likely |
| 23 | Function overrides: from 24H2, `ntoskrnl.exe` and `hal.dll` carry a dynamic value relocation table entry of type 7 (`IMAGE_DYNAMIC_RELOCATION_FUNCTION_OVERRIDE`). Winload picks a variant of functions like `memset` per CPU and patches the call sites. Without it, `MiInitializeFunctionOverrides` bugchecks 0x1a / 0x301 | 26100 on | PR #144; type value from [LIEF](https://lief.re/doc/stable/rust/lief/pe/dynamic_relocation/constant.IMAGE_DYNAMIC_RELOCATION_FUNCTION_OVERRIDE.html) | Likely |
| 24 | `KernelScpReserveSize` must be at least the size of the KSCP sections of the kernel and HAL. Otherwise a later bugcheck in `MmProbeAndLockPages`. PR #144 sets it from 22000 on | seen on 26100 | PR #144 diff | Likely |
| 25 | `KernelLargeStackSize` must be set. Winload writes 0x12000. If zero, the maximum stack expansion wraps to about 4 GB | 26100 on | PR #144 (read from a real winload boot). quibblekibble writes 0x14000 instead | Likely for 0x12000 |
| 26 | `AttachedHives` must hold a SYSTEM hive entry with flags 1 and two log buffers that are not NULL. Winload gives 0x6b38 bytes each. Otherwise `CmpInitializePreloadedHives` bugchecks 0x67 | 26100 on | PR #144. quibblekibble does it only from build 28000 | Likely |
| 27 | `OsLoaderSecurityVersion` must be 2. Otherwise bugcheck `LOADER_ROLLBACK_DETECTED` (0x196) | 26100 on | PR #144 diff comment | Likely |
| 28 | `MajorRelease` should hold the NTDDI code of the release. SDK values: CO 0x0A00000B, NI 0x0A00000C, CU 0x0A00000D, GE 0x0A000010 ([mingw-w64 sdkddkver.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/sdkddkver.h)). PR #144 maps 22000 to CO, 22621 to NI, 22631 to CU, 26100 to GE. quibblekibble uses other values and still boots, so the kernel may not check it | all | PR #144, SDK | Unverified that winload writes these |
| 29 | Hypercall page: if the CPU reports a Microsoft-compatible hypervisor (CPUID 0x40000001 returns "Hv#1"), winload enables the hypercall page and fills `HypercallCodeVa`. If it stays NULL, the kernel maps its own page with NX set at the upper levels and faults at once: bugcheck 0xd1, hang at "Calling KiSystemStartup" | all, Windows 10 too | PR #143 | Likely |
| 30 | KVA shadowing (the Meltdown mitigation): on some CPUs the kernel takes this path and expects a different GDT / IDT / TSS layout. Then Quibble hangs at "Booting Windows". Seen on KVM, VMware and real hardware | Windows 10 22H2 too | [#88](https://github.com/maharmstone/quibble/issues/88), [#142](https://github.com/maharmstone/quibble/issues/142) (author and kyeon-go). No public patch | Likely cause, fix unknown |
| 31 | The IDT, TSS and GDT sit at new places inside the 7-page block on 26100: IDT at 0, TSS at 0x1000, GDT at 0x2fb0 | 26100 | quibblekibble only | Unverified |
| 32 | `win32k.sys` must be preloaded and bound to `ext-win-ntos-win32k` | 28000 and later Insider builds only | quibblekibble only | Unverified |
| 33 | Hypervisor and Secure Kernel (VBS): winload normally loads `hvloader` and starts Hyper-V when the boot settings ask for it. Without it, Windows 11 runs with VBS and HVCI off. Nothing in the sources says Windows 11 refuses to boot without it | all | General knowledge, not sourced here | Unverified |

### 2.3 Build 26300

Vergilius has no data past 25H2 (26200). kyeon-go reports in
[#142](https://github.com/maharmstone/quibble/issues/142) that 26300.9711 boots with their
own patches, on VMware and on a Samsung laptop. Those patches are not public. So the
26300 layout is **unknown**. The safe guess is that it is at least the 25H2 layout.

## 3. What Quibble does today

| # | Quibble today | File and line |
|---|---|---|
| 1, 2 | Uses `LOADER_PARAMETER_BLOCK_WIN10` (0x160) for every version 10.0 build. No `MemoryDescriptorTree` | [boot.cpp:255-256](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L255-L256), [win.h:4263](https://github.com/maharmstone/quibble/blob/7402412/src/win.h#L4263) |
| 3 | `MEMORY_ALLOCATION_DESCRIPTOR` is the 0x28 layout. The list is built with that size | [win.h:4573-4578](https://github.com/maharmstone/quibble/blob/7402412/src/win.h#L4573-L4578), [mem.cpp:524-543](https://github.com/maharmstone/quibble/blob/7402412/src/mem.cpp#L524-L543) |
| 4 to 8 | Uses the 21H1 layout (0xe38) for every build from 19043. `LOADER_PARAMETER_EXTENSION_WIN11` (0xed8) and `_WIN11_22H2` (0xf20) exist in `win.h` but are unused | [boot.cpp:425-427](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L425-L427), [win.h:3351](https://github.com/maharmstone/quibble/blob/7402412/src/win.h#L3351), [win.h:3620](https://github.com/maharmstone/quibble/blob/7402412/src/win.h#L3620) |
| 10, 11, 12, 14 | No 24H2 or 25H2 layout. `RetpolineReserveSize` and `KernelLargeStackSize` stay zero | none |
| 15 | Never fills `CodeIntegrityData` | none |
| 19 | Packs images one after another, page aligned only | [boot.cpp:3583-3590](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L3583-L3590) |
| 20 | 12 PCR pages | [win.h:72](https://github.com/maharmstone/quibble/blob/7402412/src/win.h#L72), [boot.cpp:2856-2868](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L2856-L2868) |
| 22 | Initialises `FirmwareDescriptorListHead`, `BootApplicationPersistentData`, `AttachedHives`, `HalExtensionModuleList`, `ApiSetSchemaExtensions`. Not the three Windows 11 lists | [boot.cpp:516-535](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L516-L535) |
| 23 | No function override support | none |
| 26 | `AttachedHives` stays empty | [boot.cpp:524](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L524) |
| 27 | `OsLoaderSecurityVersion` is 1 from 1511 on | [boot.cpp:326-329](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L326-L329) |
| 28 | `MajorRelease` stops at `NTDDI_WIN10_20H1` (0x0A000008) | [boot.cpp:498-514](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L498-L514) |
| 29 | Never sets `HypercallCodeVa` | none |
| 30, 31 | One fixed layout from 20H2: GDT at the start, TSS at 0x400, IDT at page 3 of a 7-page block. The comment guesses it is for KVA shadowing | [boot.cpp:4019-4056](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L4019-L4056) |
| other | `AcpiTable` is set to 1, copied from FreeLoader. The code calls it a guess | [boot.cpp:517](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L517) |

## 4. The "Loaded pcw.sys" hang, causes ranked

**Where the hang is.** The screenshot in
[#92](https://github.com/maharmstone/quibble/issues/92) (Windows 11 22621.1631) ends with:

```
Booting NT version 10.0.22621.1631.
Sequence1 != Sequence2.
Invalid checksum.
Hive is dirty.
...
Loaded hal.dll at fffff80801047000.
Loaded pcw.sys at fffff8080104d000.
```

Quibble prints "Loaded X" each time it reads one image from disk
([boot.cpp:2461-2470](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L2461-L2470)).
A normal boot prints this line for every boot driver, then "Booting Windows..."
([boot.cpp:4272](https://github.com/maharmstone/quibble/blob/7402412/src/boot.cpp#L4272)),
and only then jumps to the kernel. Here pcw.sys is the third image, and "Booting
Windows..." never appears. So this hang happens **inside Quibble, before the kernel
runs**. None of the layout differences in section 2 can explain it: the loader block is
not built yet. The screen is a photo of a monitor, so it is real hardware.

Ranked from most to least likely:

1. **Quibble stalls reading or loading the next boot image.** Likely, cause unknown. The
   reporter had enabled "OS Compression", so system files are stored compressed (the WOF
   format). The `ntfs-efi` driver does support that format (its `src/ebiggers` folder has
   XPRESS and LZX decoders), so a bug or a very slow path there is possible but not proven.
   The hive also had to be recovered ("Hive is dirty"), which may change the driver list.
   Unverified.
2. **The text output stops, not the loader.** Possible, low. Issue #88 shows that boots
   can sit for about 2 minutes with no output and then succeed. A slow disk read would
   look the same. Unverified.
3. **Kernel-side causes, once the loader gets past this point.** Each of these would stop
   the boot after "Booting Windows..." or "Calling KiSystemStartup...", not at pcw.sys.
   For 22000 and 22621 they are, most likely first:
   - **Wrong extension layout** (rows 4 and 5). The kernel reads `ApiSetSchema`,
     `KdDebugDevice`, `CodeIntegrityData` and `HypercallCodeVa` 0x20 bytes away from where
     Quibble wrote them. It also walks two list heads that hold Quibble's `SystemTime`.
     Sure that this is wrong, so it will fail.
   - **Memory descriptors at 0x28 bytes** (row 3). The kernel reads `MemoryType` where
     Quibble wrote `BasePage`. Sure that this is wrong.
   - **Hypercall page** (row 29) under QEMU with Hyper-V enlightenments, which libvirt
     turns on for Windows guests by default. Likely on our lab.
   - **KVA shadow layout** (row 30) under KVM. Likely on our lab: #88 and #142 report it
     for Windows 10 22H2 too, and kyeon-go confirms it is the Spectre path.
   - **Images not 64 KB aligned** (row 19) and **12 PCR pages** (row 20). Likely.
   - For 26100 and later, also rows 23 to 27.

**What this means for Windows 10.** Windows 10 22H2 in QEMU with KVM can already break on
rows 29 and 30. Test it with and without Hyper-V
enlightenments and with the `-cpu` model fixed, so a failure there is not blamed on
btrfs.

## 5. What is unknown, and how a debugger settles it

**Unknown:**

- **#92 hang:** which image comes after pcw.sys, and what stalls. It is UEFI-side.
- **Layout of 26300 and later:** no public symbols data was found.
- **`BOOT_DRIVER_LIST_ENTRY`:** not compared across builds.
- **`MajorRelease`:** what real winload writes, and whether the kernel checks it.
- **Extension `Size`:** whether the kernel accepts a larger value. PR #144 writes 0x1130
  (the 25H2 size) on 24H2, whose real size is 0x1120.
- **KVA shadow layout:** what GDT, IDT and TSS layout the kernel expects. No public
  patch exists.
- **Zeroed 24H2 fields:** what is lost when they stay zero (`DriverProxyReserveSize`,
  `FunctionOverrideCapabilityMask`, the ELAM hive in `AttachedHives`). PR #144 says boot
  works without them.
- **VBS and HVCI:** whether they can be on without our loader starting the hypervisor.
  Memory integrity with our own loader needs this.

**How to settle each one in QEMU.** WinDbg is Microsoft's debugger. KDNET is its network
transport, and the kernel also speaks it over a serial port.

1. **Reference dump with stock winload.** Boot the same VM image with the real
   `bootmgfw.efi`, with `bcdedit /debug on` and KDNET or serial. Break at the first
   kernel breakpoint, then run `dt nt!_LOADER_PARAMETER_BLOCK poi(nt!KeLoaderBlock)` and
   `dt nt!_LOADER_PARAMETER_EXTENSION` on its `Extension`. This gives the real
   `MajorRelease`, `Size`, `KernelLargeStackSize`, `KernelScpReserveSize`, PCR size and
   `AttachedHives` entries. PR #144 found its last two fixes this way. Do it early,
   because the kernel frees the loader block after start-up.
2. **Before KD works, use QEMU's gdb stub.** Start QEMU with `-s -S` and attach gdb. Put
   breakpoints on `KiSystemStartup`, `KeBugCheckEx` and `KiDispatchException`, with
   addresses from the kernel's public symbols. A bugcheck code and its four parameters
   name the failing check directly, such as 0x1a / 0x1019. PR #144 used VMware's gdb stub
   the same way.
3. **Silent hangs: dump the memory.** Run `dump-guest-memory` in the QEMU monitor, then
   open the dump in WinDbg. PR #143 found the hypercall bug this way when serial KD
   showed nothing.
4. **For the #92 loader hang.** WinDbg cannot help: the kernel never ran. Use OVMF's debug
   log (`-debugcon file:ovmf.log -global isa-debugcon.iobase=0x402`) and gdb on the
   loader. Or add a print before each file open and read. A test image with and without
   CompactOS, on NTFS and on btrfs, splits filesystem causes from loader causes.
5. **For KVA shadowing.** Boot with KVM, break in `KiSystemStartup` with gdb, and compare
   the GDT, IDT and TSS the kernel sets up with stock winload against Quibble's. The
   registry switch `FeatureSettingsOverride` turns the mitigation off and on, so both
   paths can be tested on one CPU. Unverified that this switch covers the boot path.

## Sources

- Quibble issues [#88](https://github.com/maharmstone/quibble/issues/88),
  [#92](https://github.com/maharmstone/quibble/issues/92),
  [#105](https://github.com/maharmstone/quibble/issues/105),
  [#142](https://github.com/maharmstone/quibble/issues/142).
- Quibble PRs [#143](https://github.com/maharmstone/quibble/pull/143) and
  [#144](https://github.com/maharmstone/quibble/pull/144), read on 2026-12-26.
- [Vergilius Project, x64 kernels](https://www.vergiliusproject.com/kernels/x64): Windows 10
  22H2 and Windows 11 21H2, 22H2, 23H2, 24H2, 25H2.
- [Geoff Chappell, LOADER_PARAMETER_EXTENSION](https://www.geoffchappell.com/studies/windows/km/ntoskrnl/inc/api/arc/loader_parameter_extension/index.htm)
  and [LOADER_PARAMETER_BLOCK](https://www.geoffchappell.com/studies/windows/km/ntoskrnl/inc/api/arc/loader_parameter_block.htm).
  They stop at Windows 10 2004, and agree with Quibble there: extension 0xDF0, block 0x160.
- [mingw-w64 sdkddkver.h](https://github.com/mingw-w64/mingw-w64/blob/master/mingw-w64-headers/include/sdkddkver.h)
  for the NTDDI values.
- [testednation/quibblekibble](https://github.com/testednation/quibblekibble), treated as
  unverified.
- **Not read in depth:** ReactOS FreeLoader (`winldr`). It targets the NT 5.2 and 6.x
  layouts, so it helps with the overall flow but not with Windows 11 fields. No public
  write-up was found on `KernelScpReserveSize` or the Windows 11 changes to winload.
