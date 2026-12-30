"""Starts the tools, counts what they find in each file, and compares the counts with baseline.txt.

tools/check/check.sh runs this in the container. /repo is a copy of the code, and /out is target/check.
"""

import json
import re
import subprocess
import sys
import time
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

LONGEST_FILE = 500
BASELINE = "tools/check/baseline.txt"
CODE = (".rs", ".c", ".h", ".cpp", ".S", ".s", ".asm", ".cs", ".sh", ".ps1", ".py", ".cmake", ".blood")
# Whole files from other projects, as LICENSES/README.md names them. We don't shape those.
COPIED = (
    "system/driver/libs/",
    "system/bootloader/libs/",
    "system/driver/src/btrfs.h",
    "system/driver/src/disk/checksums/blake2-impl.h",
    "system/driver/src/disk/checksums/blake2b-ref.c",
    "system/driver/src/disk/checksums/sha256.c",
    "system/driver/src/files/fsrtl.c",
    "system/bootloader/src/btrfs/btrfs.h",
    "system/bootloader/src/btrfs/lzo.c",
)
# In a driver, each of these stops the whole computer.
CAN_PANIC = ("unwrap_used", "expect_used", "panic", "unreachable", "todo", "unimplemented", "indexing_slicing", "string_slice")
WINDOWS = "x86_64-pc-windows-gnu"


class ToolError(Exception):
    pass


def run(*command, ok=(0,), stdin=None):
    """The output of a tool. A tool that breaks stops the check: silence must never look like clean code."""
    try:
        done = subprocess.run(command, input=stdin, capture_output=True, text=True, errors="replace", cwd="/repo", timeout=600)
    except subprocess.TimeoutExpired:
        raise ToolError(f"{command[0]} did not end in 10 minutes") from None
    if done.returncode not in ok:
        raise ToolError(f"{command[0]} ended with {done.returncode}\n{done.stdout[-3000:]}{done.stderr[-3000:]}")
    return done.stdout


def in_parts(files, work, parts=8):
    """Splits the files over several processes of a slow tool."""
    with ThreadPoolExecutor(parts) as pool:
        return "".join(pool.map(work, filter(None, (files[i::parts] for i in range(parts)))))


# Each check gives lines of (file, text). One line is one finding.
# rustfmt and shfmt say nothing here about a file they can't read. clippy and shellcheck do.


def long_files(files):
    for file in files:
        lines = Path("/repo", file).read_bytes().count(b"\n")
        if file.endswith(CODE) and not file.startswith(COPIED) and lines > LONGEST_FILE:
            yield file, lines


def copies(_):
    run("jscpd", "--config", "tools/check/jscpd.json", "--ignore", ",".join(f"**/{c}**" for c in COPIED), "--output", "/out", ".")
    lines, texts = defaultdict(set), defaultdict(list)
    for copy in json.loads(Path("/out/jscpd-report.json").read_text())["duplicates"]:
        one, two = copy["firstFile"], copy["secondFile"]
        for a, b in (one, two), (two, one):
            lines[a["name"]].update(range(a["start"], a["end"] + 1))
            texts[a["name"]].append(f"lines {a['start']}-{a['end']} are also in {b['name']}:{b['start']}")
    for file, copied in lines.items():
        yield file, len(copied), texts[file]


def rust_format(files):
    out = run("rustfmt", "--check", "--color", "never", *files, ok=(0, 1))
    # A file is read once more for each file that names it as a module.
    for file, line in sorted(set(re.findall(r"^Diff in /repo/(.+?):(\d+):?$", out, re.M))):
        yield file, f"line {line}: run rustfmt"


def clippy(_):
    everything = ("--workspace", "--all-targets")
    # The tests of the installer only build on Linux.
    jobs = [("linux", everything, ()), ("windows", ("--workspace", "--target", WINDOWS), ())]
    core = "system/driver/core/Cargo.toml"
    if Path("/repo", core).exists():
        wanted = json.loads(run("cargo", "metadata", "--offline", "--format-version", "1", "--manifest-path", core))
        # Its own build fails when one of these crates needs std, so that needs no rule.
        strict = tuple(arg for lint in CAN_PANIC for arg in ("-W", f"clippy::{lint}"))
        for package in wanted["packages"]:
            if package["source"] is None:
                manifest = ("--manifest-path", package["manifest_path"], "--lib", "--release", "--target", WINDOWS)
                jobs.append(("driver", manifest, strict))
    by_folder = defaultdict(list)
    for folder, args, lints in jobs:
        command = ("cargo", "clippy", "--offline", "--quiet", "--message-format", "json", "--target-dir", f"/out/{folder}", *args)
        by_folder[folder].append((*command, "--", *lints))
    with ThreadPoolExecutor() as pool:
        outputs = pool.map(lambda commands: [run(*c, ok=(0, 101)) for c in commands], by_folder.values())
        messages = [json.loads(line) for out in outputs for part in out for line in part.splitlines()]
    found = set()
    for message in (m["message"] for m in messages if m["reason"] == "compiler-message"):
        for span in message["spans"]:
            if span["is_primary"]:
                file = span["file_name"].removeprefix("/repo/")
                found.add((file, f"line {span['line_start']}: {message['message']}"))
    if not found and not all(m["success"] for m in messages if m["reason"] == "build-finished"):
        raise ToolError("cargo clippy failed without naming a line")
    yield from sorted(found)


def shell_format(files):
    file = ""
    for line in run("shfmt", "-d", *files, ok=(0, 1)).splitlines():
        if line.startswith("+++ "):
            file = line[4:]
        elif line.startswith("@@ "):
            yield file, f"{line}: run shfmt"


def shellcheck(files):
    for line in in_parts(files, lambda part: run("shellcheck", "-f", "gcc", *part, ok=(0, 1))).splitlines():
        file, text = line.split(":", 1)
        yield file, f"line {text}"


def powershell(files):
    command = ("pwsh", "-NoProfile", "-File", "tools/check/powershell.ps1")
    for line in in_parts(files, lambda part: run(*command, stdin="\n".join(part)), parts=4).splitlines():
        file, text = line.split("\t", 1)
        yield file, text


def c_format(_):
    script = "/opt/clang_format/clang_format_diff.py"
    file = ""
    out = run("python3", "-I", script, "-p1", stdin=Path("/out/changed.diff").read_text(errors="replace"), ok=(0, 1))
    for line in out.splitlines():
        if line.startswith("+++ "):
            file = line[4:].split("\t")[0]
        elif line.startswith("@@ "):
            yield file, f"{line}: run clang-format on the lines you changed"


def rules(_):
    for line in run("ast-grep", "scan", "--json=stream", ok=(0, 1)).splitlines():
        found = json.loads(line)
        yield found["file"], f"line {found['range']['start']['line'] + 1}: {found['ruleId']}: {found['message']}"


def is_shell(file):
    if file.endswith(".sh"):
        return True
    with open(Path("/repo", file), "rb") as start:
        return "." not in Path(file).name and re.match(rb"#!.*\b(ba|da)?sh\b", start.readline(200)) is not None


def ends(*suffixes):
    return lambda file: file.endswith(suffixes)


# The name in the baseline, what runs, and which files it is for.
CHECKS = (
    ("lines", long_files, ends(*CODE)),
    ("copied-lines", copies, ends(*CODE)),
    ("rules", rules, ends(".rs", ".c", ".h", ".cpp")),
    ("rustfmt", rust_format, ends(".rs")),
    ("clippy", clippy, ends(".rs", "Cargo.toml", "Cargo.lock")),
    ("shfmt", shell_format, is_shell),
    ("shellcheck", shellcheck, is_shell),
    ("powershell", powershell, ends(".ps1")),
    ("clang-format", c_format, ends(".c", ".h", ".cpp")),
)


def measure(files):
    """The counts as {(file, check): count}, and what to show for each."""
    counts, texts = {}, {}

    def one(check):
        name, work, wants = check
        mine = [file for file in files if wants(file)]
        started = time.monotonic()
        return name, list(work(mine)) if mine else [], time.monotonic() - started

    with ThreadPoolExecutor() as pool:
        for name, found, seconds in pool.map(one, CHECKS):
            print(f"  {name}: {seconds:.1f} s", file=sys.stderr)
            for file, first, *rest in found:
                key = file, name
                if isinstance(first, int):
                    counts[key], texts[key] = first, rest[0] if rest else []
                else:
                    counts[key] = counts.get(key, 0) + 1
                    texts.setdefault(key, []).append(first)
    return counts, texts


def read_baseline():
    counts = {}
    path = Path("/repo", BASELINE)
    for line in path.read_text().splitlines() if path.exists() else ():
        if line and not line.startswith("#"):
            file, numbers = line.split("\t")
            for number in numbers.split():
                check, count = number.split("=")
                counts[file, check] = int(count)
    return counts


def write_baseline(counts):
    by_file = defaultdict(list)
    for (file, check), count in sorted(counts.items()):
        by_file[file].append(f"{check}={count}")
    head = "# What the checks found in old code. A count may only go down. See tools/check/README.md.\n"
    Path("/out/baseline.txt").write_text(head + "".join(f"{file}\t{' '.join(n)}\n" for file, n in by_file.items()))


def main():
    mode = sys.argv[1]
    files = [f for f in Path("/out/files").read_text().split("\0") if f and Path("/repo", f).is_file()]
    started = time.monotonic()
    counts, texts = measure(files)
    old = read_baseline()
    # A commit answers for its own files only. A change in one Rust file can break another one, so those all count.
    mine = set(files)
    counts = {key: count for key, count in counts.items() if mode != "staged" or key[0] in mine or key[1] == "clippy"}
    first = mode == "update" and not old
    higher = {} if first else {key: count for key, count in counts.items() if count > old.get(key, 0)}
    for (file, check), count in sorted(higher.items()):
        before = old.get((file, check), LONGEST_FILE if check == "lines" else 0)
        print(f"{file}: {check} is {count}, at most {before} is allowed")
        for text in texts[file, check][:20]:
            print(f"    {text}")
    if higher:
        print(f"FAIL: {len(higher)} counts are too high. tools/check/README.md says what to do.")
        return 1
    if mode == "update":
        write_baseline(counts)
    lower = 0 if mode == "staged" else sum(counts.get(key, 0) < count for key, count in old.items())
    if lower:
        print(f"{lower} counts went down." + ("" if mode == "update" else " Keep that with: tools/check/check.sh update"))
    print(f"PASS: {len(files)} files in {time.monotonic() - started:.1f} s")
    return 0


try:
    sys.exit(main())
except ToolError as error:
    print(f"error: {error}", file=sys.stderr)
    sys.exit(2)
