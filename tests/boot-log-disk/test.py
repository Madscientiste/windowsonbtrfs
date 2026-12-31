"""The checks of tests/boot-log-disk/test.sh. usage: test.py LOADER_FOLDER WORK_FOLDER [PART]..."""
import concurrent.futures
import os
import re
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [f"{HERE}/../boot-log", f"{HERE}/../../tools/lab"]
import bootlog
import qmp

LOADER, WORK = sys.argv[1:3]
LOSE = f"{HERE}/../../tools/lab/lose-writes.py"
# There is no such disk, so each start ends with this step. The loader then waits for a key.
LAST = "opening the disk of Windows"
MENU = "[FREELOADER]\nDefaultOS=W\nTimeOut=0\n[Operating Systems]\nW=\"Windows\"\n[W]\n" \
       "SystemPath=btrfs(00000000-0000-0000-0000-000000000000)\\Windows\nOptions=/KEY=1.2.3.4 /SUBVOL=101\n"


def facts(lines):
    return dict(line.split(": ", 1) for line in lines[1:] if line[0].isalpha())


def tool(*args, **more):
    return subprocess.run(args, check=True, capture_output=True, **more).stdout


def new_disk(name, log=None, wait=0, loader=None):
    disk = f"{WORK}/{name}.raw"
    tool("truncate", "-s", "302M", disk)
    tool("sfdisk", disk, input=b"label: gpt\nstart=2048, size=614400, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n")
    tool("mkfs.fat", "-F", "32", "-S", "512", "--offset", "2048", disk, "307200")
    esp = f"{disk}@@1M"
    tool("mmd", "-i", esp, "::/EFI", "::/EFI/Boot", "::/EFI/WindowsOnBtrfs")
    tool("mcopy", "-i", esp, loader or f"{LOADER}/quibble.efi", "::/EFI/Boot/bootx64.efi")
    tool("mcopy", "-i", esp, "-", "::/EFI/Boot/freeldr.ini", input=MENU.replace("TimeOut=0", f"TimeOut={wait}").encode())
    if log:
        tool("mcopy", "-i", esp, "-", bootlog.PLACE, input=log)
    return disk, esp


def old_log(last):
    """A log that already holds the starts up to this number."""
    parts = [b"\n".rjust(bootlog.BLOCK)] * bootlog.BLOCKS
    for n in range(max(1, last - 63), last + 1):
        text = f"=== start {n} ===\ntime: 2026-01-01 00:00:00\n   0.01 s  handed over to Windows\n"
        parts[n % 64] = text.encode().ljust(bootlog.BLOCK - 1) + b"\n"
    return b"".join(parts)


def reached(esp, number, last=LAST):
    lines = bootlog.blocks(bootlog.read(esp) or bytes([32]) * bootlog.SIZE).get(number, [])
    return bootlog.steps(lines)[-1:] == [last]


def menu_shows(disk, vm):
    """The blue of the Windows logo is only on the screen with the menu, as in tests/snapshot/keys.py."""
    qmp.cmd(vm, "screendump", filename=f"{disk}.ppm")
    return open(f"{disk}.ppm", "rb").read().count(b"\x00\x78\xd4") > 300


def firmware():
    for code in ("/usr/share/edk2/x64/OVMF_CODE.4m.fd", "/usr/share/OVMF/OVMF_CODE_4M.fd"):
        if os.path.exists(code):
            return code, code.replace("CODE", "VARS")
    sys.exit("no OVMF firmware found")


def boot(disk, done, record=None, starts=1, secure=False):
    """Starts the VM and resets it until done(n, control) was true for each start. Then the power goes."""
    code, variables = firmware()
    machine = "q35,accel=kvm"
    if secure:  # the firmware settings of a lab VM, which trust the key of tools/lab/sign-efi.sh
        code, variables = code.replace("CODE_4M", "CODE_4M.secboot").replace("CODE.4m", "CODE.secboot.4m"), secure
        machine += ",smm=on"
    shutil.copyfile(variables, f"{disk}.vars")
    drive = f"driver=raw,file.filename={disk},cache.no-flush=on"  # a busy computer would make the log pause
    if record:
        subprocess.run(["truncate", "-s", "2G", record], check=True)
        drive = f"driver=blklogwrites,file.driver=raw,file.file.filename={disk},log.driver=file,log.filename={record}," \
                "file.file.cache.no-flush=on,log.cache.no-flush=on"
    vm = subprocess.Popen(
        [f"{HERE}/../../tools/lab/place.py", "qemu-system-x86_64", "-name", "lab-bootlog-disk",
         "-machine", machine, "-cpu", "host", "-m", "512",
         "-drive", f"if=pflash,format=raw,readonly=on,file={code}", "-drive", f"if=pflash,format=raw,file={disk}.vars",
         "-drive", f"if=none,id=sys,{drive}", "-device", "nvme,serial=lab,drive=sys,bootindex=1",
         "-display", "none", "-nic", "none", "-serial", f"file:{disk}.serial", "-qmp", f"unix:{disk}.qmp,server=on,wait=off"])
    try:
        while not os.path.exists(f"{disk}.qmp"):
            assert vm.poll() is None, "QEMU did not start"
            time.sleep(0.05)
        control = qmp.connect(f"{disk}.qmp")
        for n in range(starts):
            end = time.time() + 60
            while not done(n, control):
                assert vm.poll() is None, "QEMU stopped"
                assert time.time() < end, "the start did not come so far"
                time.sleep(0.1)
            if n + 1 < starts:
                qmp.cmd(control, "system_reset")
        qmp.cmd(control, "quit")
        vm.wait(20)
    finally:
        vm.kill()
        vm.wait()
        os.path.exists(f"{disk}.qmp") and os.unlink(f"{disk}.qmp")


def fsck(disk):
    part = f"{disk}.part"
    tool("dd", f"if={disk}", f"of={part}", "bs=1M", "skip=1", "count=300", "conv=sparse")
    out = subprocess.run(["fsck.fat", "-n", part], capture_output=True, text=True)
    os.unlink(part)
    # Two lines have no finding: the version, and the number of files.
    return "" if out.returncode == 0 else "\n".join(line for line in out.stdout.split("\n") if not re.match(r"fsck|.* files, ", line))


def check(what, good):
    print(("ok: " if good else "FAIL: ") + what, flush=True)
    if not good:
        sys.exit(1)


def missing():
    disk, esp = new_disk("installed", open(f"{LOADER}/boot.log", "rb").read())
    boot(disk, lambda n, vm: reached(esp, n + 1), starts=2)
    check("the empty log of the installer is used", sorted(bootlog.blocks(bootlog.read(esp))) == [1, 2])
    disk, esp = new_disk("missing")
    boot(disk, lambda n, vm: reached(esp, n + 1), starts=3)
    found = bootlog.blocks(bootlog.read(esp))
    about = facts(found[3])
    print("\n".join(found[3]))
    check("a missing log is made, and three starts are in it", sorted(found) == [1, 2, 3])
    check("the key of the debugger is not in it", "1.2.3.4" not in str(found) and about["options"] == "KEY=hidden SUBVOL=101")
    check("the choice is a number", about["choice"] == "snapshot 257" and about["secure boot"] == "off")
    check("the partition is clean", fsck(disk) == "")


def many():
    last = 126
    disk, esp = new_disk("many", old_log(last))
    starts = int(os.environ.get("STARTS", 4))
    before = tool("mdir", "-i", esp, "::/EFI/WindowsOnBtrfs").split(b"bytes free")[0].split(b"\n")[-1]
    boot(disk, lambda n, vm: reached(esp, last + 1 + n), starts=starts)
    after = tool("mdir", "-i", esp, "::/EFI/WindowsOnBtrfs").split(b"bytes free")[0].split(b"\n")[-1]
    found = bootlog.blocks(bootlog.read(esp))
    check(f"after {last + starts} starts, the log holds the newest 64", sorted(found) == list(range(last + starts - 63, last + starts + 1)))
    check("the log took no more space", before == after)
    check("the partition is clean after many starts", fsck(disk) == "")

    disk, esp = new_disk("highest", old_log(999999999))
    boot(disk, lambda n, vm: reached(esp, n + 1), starts=2)
    check("after the highest number, the log begins again", sorted(bootlog.blocks(bootlog.read(esp))) == [1, 2])


def no_log():
    for name in ("read-only", "full"):
        disk, esp = new_disk(name, old_log(5) if name == "read-only" else None, wait=30)
        if name == "full":
            free = int(tool("mdir", "-i", esp, "::/").decode().split("bytes free")[0].split("\n")[-1].replace(" ", ""))
            tool("mcopy", "-i", esp, "-", "::/full", input=bytes(free - 65536))
        else:
            tool("mattrib", "-i", esp, "+r", bootlog.PLACE)
        before = bootlog.read(esp)
        boot(disk, lambda n, vm: menu_shows(disk, vm))
        check(f"{name}: the menu still comes, and nothing was written", bootlog.read(esp) == before and fsck(disk) == "")


def cuts(name, log):
    """Records one start, then cuts the power after each of its writes."""
    disk, esp = new_disk(name, log)
    tool("cp", "--sparse=always", disk, f"{disk}.before")
    number = 101 if log else 1
    boot(disk, lambda n, vm: reached(esp, number), record=f"{disk}.writes")
    return cut_everywhere(disk)


def cut_everywhere(disk):
    entries = int(tool("python3", "-I", LOSE, "info", f"{disk}.writes").split()[0])

    def one(cut):
        entry, seed = cut
        copy = f"{disk}.{entry}-{seed}"
        tool("cp", "--sparse=always", f"{disk}.before", copy)
        tool("python3", "-I", LOSE, "cut", f"{disk}.writes", copy, str(seed), str(entry))
        problem, data = fsck(copy), bootlog.read(f"{copy}@@1M")
        os.unlink(copy)
        return problem, data

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        results = list(pool.map(one, [(e, s) for e in range(1, entries + 1) for s in range(1, 5)]))
    return results


def cut_later():
    old = bootlog.blocks(old_log(100))
    del old[37]  # start 101 takes the place of this one
    results = cuts("cut-later", old_log(100))
    bad = [problem for problem, _ in results if problem]
    check(f"after {len(results)} power cuts, the partition is clean {bad[:1]}", len(results) > 40 and not bad)
    check("no cut damaged an older start", all(old.items() <= bootlog.blocks(data).items() for _, data in results))


def cut_first():
    results = cuts("cut-first", None)
    lost = [problem for problem, _ in results if problem]
    # fsck.fat's words for space that no file uses. Anything else would be damage.
    harmless = r"\s*(Reclaimed \d+ unused clusters? \(\d+ bytes\)\.|Free cluster summary wrong .*|Auto-correcting\.|" \
               r"FATs differ .*|Using first FAT\.|Leaving filesystem unchanged\..*)?"
    bad = [line for problem in lost for line in problem.split("\n") if not re.fullmatch(harmless, line)]
    check(f"the first start: {len(results)} cuts, {len(lost)} only lost free space {bad[:3]}", len(results) > 40 and not bad)


def version(loader):
    """What this loader writes in its log."""
    found = re.findall(rb"([0-9a-f]{7,}\+? \d{4}-\d\d-\d\d)\0", open(loader, "rb").read())
    assert len(found) == 1, found
    return found[0].decode()


def log_after(*ends):
    """A log whose newest starts ended with these steps. OTHER + step: that start had another loader. SNAPSHOT + step: it
    was the start of a snapshot."""
    data = bytearray(old_log(10))
    for n, end in enumerate(ends, 11):
        name = "another one" if end.startswith(OTHER) else version(f"{LOADER}/quibble.efi")
        choice = "choice: snapshot 257\n" if end.startswith(SNAPSHOT) else ""
        end = end.removeprefix(OTHER).removeprefix(SNAPSHOT)
        text = f"=== start {n} ===\nloader: {name}\n{choice}   0.01 s  loading files\n   0.02 s  {end}\n".encode()
        data[n * 2048 : (n + 1) * 2048] = text.ljust(2047) + b"\n"
    return bytes(data)


def older(loader, to):
    """The same loader with another version in its log."""
    old = version(loader).encode()
    open(to, "wb").write(open(loader, "rb").read().replace(old, b"the older one".ljust(len(old) - 1, b".") + b"\0"))


def count(name, ends, keys, spare=True, secure=None, signed=False):
    """One start after those ends. Returns the menu's sentence and the blocks that are new in the log."""
    folder, old = LOADER, f"{WORK}/{name}-build"
    os.makedirs(old)
    shutil.copy(f"{LOADER}/btrfs.efi", old)
    older(f"{LOADER}/quibble.efi", f"{old}/quibble.efi")
    if secure:
        for source in (LOADER, old):
            tool(f"{HERE}/../../tools/lab/sign-efi.sh", source, f"{old}-signed-{source == old}")
        folder, old = f"{old}-signed-False", f"{old}-signed-True" if signed else old
    disk, esp = new_disk(name, log_after(*ends), wait=3, loader=f"{folder}/quibble.efi")
    tool("mcopy", "-i", esp, "-", "::/EFI/WindowsOnBtrfs/freeldr.ini", input=MENU.encode())
    if spare:
        tool("mcopy", "-i", esp, f"{old}/quibble.efi", "::/EFI/WindowsOnBtrfs/loader-old.efi")
    first, pressed = 11 + len(ends), []

    def done(_, vm):
        if keys and not pressed and menu_shows(disk, vm):
            qmp.ppm_to_png(f"{disk}.ppm", f"{WORK}/{name}.png")
            for key in keys:
                qmp.cmd(vm, "send-key", keys=[{"type": "qcode", "data": key}])
                time.sleep(0.5)
            pressed.append(True)
        found = bootlog.blocks(bootlog.read(esp))
        ends = [bootlog.steps(found[n])[-1] for n in (first, first + 1) if n in found]
        return LAST in ends or "the older boot loader did not start Windows" in ends

    boot(disk, done, secure=secure)
    said = re.findall(rb"LOADER-LOG (.*)\r", open(f"{disk}.serial", "rb").read())[0].decode()
    return said, {n: lines for n, lines in bootlog.blocks(bootlog.read(esp)).items() if n >= first}


OTHER = "another loader: "
SNAPSHOT = "a snapshot: "
MENU_OFF = "waiting for a choice"
GOOD, HANG = "handed over to Windows", "still busy with: linking file 47, btrfs.sys, to ntoskrnl.exe"


def failed():
    said, new = count("failed", [GOOD, HANG], ["up", "ret"])
    check(f"the menu says: {said}", said == "The last start with this boot loader stopped before Windows at this step: linking file 47, btrfs.sys, to ntoskrnl.exe.")
    check("the last entry of the menu starts the older loader",
          bootlog.steps(new[13])[-1] == "starting the older boot loader" and facts(new[14])["loader"].startswith("the older one"))
    said, new = count("nobody", ["linking files", "linking files", "stopped: page fault at loader+12."], [])
    check(f"the menu says: {said}", said == "The last 3 starts with this boot loader stopped before Windows, the last one with this message: page fault at loader+12.")
    check("without a person, the new loader goes on", list(new) == [14] and bootlog.steps(new[14])[-1] == LAST)


def remembered():
    """The failure stays until this loader works again."""
    for name, ends, starts in (("switched-off", [HANG, MENU_OFF], "start"),
                               ("older-worked", [HANG, "starting the older boot loader", OTHER + GOOD], "start"),
                               ("twice", [GOOD, HANG, OTHER + GOOD, MENU_OFF, HANG], "2 starts")):
        said, new = count(name, ends, ["up", "ret"])
        check(f"{name}: the menu still says: {said}", said.startswith(f"The last {starts} with this boot loader stopped"))
        check(f"{name}: and it still offers the older loader", len(new) == 2)


def good():
    for name, end in (("good", GOOD), ("other-failed", OTHER + HANG)):
        said, new = count(name, [HANG, GOOD, end], ["up", "ret"])
        check(f"{name}: the menu says nothing and offers nothing", said == "" and list(new) == [14] and bootlog.steps(new[14])[-1] == LAST)
    said, new = count("no-spare", [HANG], ["up", "ret"], spare=False)
    check("without an older loader, the menu does not offer one", said != "" and list(new) == [12] and bootlog.steps(new[12])[-1] == LAST)


def snapshot():
    """A snapshot that can't start says nothing about the boot loader."""
    said, new = count("snapshot", [GOOD, SNAPSHOT + HANG], ["up", "ret"])
    check(f"the menu says: {said}", said == "The last start was a snapshot. It stopped before Windows.")
    check("after a snapshot that failed, the menu offers no older loader", list(new) == [13] and bootlog.steps(new[13])[-1] == LAST)
    said, new = count("snapshot-too", [HANG, SNAPSHOT + HANG], ["up", "ret"])
    check(f"a failure of the loader stays: {said}", said.startswith("The last start with this boot loader stopped") and len(new) == 2)


def secure():
    for signed in (True, False):
        said, new = count(f"secure-{signed}", [HANG], ["up", "ret"], secure=os.environ["SECURE_VARS"], signed=signed)
        on = facts(new[12])["secure boot"] == "on"
        if signed:
            check("Secure Boot: a signed older loader starts", on and facts(new[13])["loader"].startswith("the older one"))
        else:
            print("\n".join(new[12]))
            check("Secure Boot: an older loader without our signature is refused", on and list(new) == [12] and
                  facts(new[12])["error"] in ("loader-old.efi returned EFI_ACCESS_DENIED", "loader-old.efi returned EFI_SECURITY_VIOLATION"))


for part in sys.argv[3:] or ["missing", "many", "no_log", "cut_later", "cut_first", "failed", "remembered", "good", "snapshot", "secure"]:
    globals()[part]()
