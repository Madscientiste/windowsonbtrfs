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
C = (".c", ".h", ".cpp", ".hpp", ".cc")
CODE = (*C, ".rs", ".S", ".s", ".asm", ".cs", ".sh", ".ps1", ".psm1", ".py", ".js", ".cmake", ".blood")
SHOWN = 20
WAYS_OUT = {
    "lines": f"A long file: split the file, or raise its number in {BASELINE} in the same commit. The review then sees it.",
    "copied-lines": f"A copy: use the code from one place. If the copy has to stay, raise both files in {BASELINE} in the same commit.",
}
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


def run(*command, ok=(0,), stdin=None, noise=None):
    """Runs a tool. Silence must never look like clean code, so a wrong exit code or a complaint is an error.

    noise is a pattern for the lines on its error output that are fine.
    """
    try:
        done = subprocess.run(command, input=stdin, capture_output=True, text=True, errors="replace", cwd="/repo", timeout=600)
    except subprocess.TimeoutExpired:
        raise ToolError(f"{command[0]} did not end in 10 minutes") from None
    complaints = [line for line in done.stderr.splitlines() if line.strip() and not (noise and re.fullmatch(noise, line))]
    if done.returncode not in ok or complaints:
        raise ToolError(f"{command[0]} ended with {done.returncode}\n{done.stdout[-3000:]}{done.stderr[-3000:]}")
    return done


def in_parts(files, work, parts=8):
    """Splits the files over several processes of a slow tool."""
    with ThreadPoolExecutor(parts) as pool:
        return "".join(pool.map(work, filter(None, (files[i::parts] for i in range(parts)))))


# Each check gives lines of (file, text). One line is one finding.


def long_files(files):
    for file in files:
        lines = len(Path("/repo", file).read_bytes().removesuffix(b"\n").split(b"\n"))
        if not file.startswith(COPIED) and lines > LONGEST_FILE:
            yield file, lines


def copies(_):
    ignore = ",".join(f"**/{path}**" for path in COPIED)
    config = ("--config", "tools/check/jscpd.json", "--ignore", ignore, "--output", "/out")
    run("jscpd", *config, ".", noise="Using config from .*")
    lines, texts = defaultdict(set), defaultdict(list)
    for copy in json.loads(Path("/out/jscpd-report.json").read_text())["duplicates"]:
        one, two = copy["firstFile"], copy["secondFile"]
        for a, b in (one, two), (two, one):
            lines[a["name"]].update(range(a["start"], a["end"] + 1))
            texts[a["name"]].append(f"lines {a['start']}-{a['end']} are also in {b['name']}:{b['start']}")
    for file, copied in lines.items():
        yield file, len(copied), texts[file]


def rust_format(files):
    out = run("rustfmt", "--check", "--color", "never", *files, ok=(0, 1)).stdout
    # A file is read once more for each file that names it as a module.
    for file, line in sorted(set(re.findall(r"^Diff in /repo/(.+?):(\d+):?$", out, re.M))):
        yield file, f"line {line}: run rustfmt"


def clippy(_):
    everything = ("--workspace", "--all-targets")
    # The tests of the installer only build on Linux.
    jobs = [("linux", everything), ("windows", ("--workspace", "--target", WINDOWS))]
    core = "system/driver/core/Cargo.toml"
    if Path("/repo", core).exists():
        fixed = ("--offline", "--locked", "--format-version", "1")
        wanted = json.loads(run("cargo", "metadata", *fixed, "--manifest-path", core, noise=".*").stdout)
        # Its own build fails when one of these crates needs std, so that needs no rule.
        strict = tuple(arg for lint in CAN_PANIC for arg in ("-W", f"clippy::{lint}"))
        for package in wanted["packages"]:
            if package["source"] is None:
                manifest = ("--manifest-path", package["manifest_path"], "--lib", "--release", "--target", WINDOWS)
                jobs.append(("driver", (*manifest, "--", *strict)))

    def lint(job):
        folder, args = job
        target = ("--target-dir", f"/out/{folder}")
        fixed = ("--offline", "--locked", "--quiet", "--message-format", "json")
        done = run("cargo", "clippy", *fixed, *target, *args, ok=(0, 101), noise=".*")
        messages = [json.loads(line) for line in done.stdout.splitlines()]
        found = set()
        for message in (m for m in messages if m["reason"] == "compiler-message"):
            for span in message["message"]["spans"]:
                if span["is_primary"]:
                    # The name starts at the root of the workspace, and the driver's crate is a workspace of its own.
                    above = Path(message["manifest_path"]).parents
                    root = next((folder for folder in above if Path(folder, span["file_name"]).is_file()), "/repo")
                    file = str(Path(root, span["file_name"])).removeprefix("/repo/")
                    found.add((file, f"line {span['line_start']}: {message['message']['message']}"))
        # Cargo can stop before it builds, and then it only says why on its error output.
        ended = [m["success"] for m in messages if m["reason"] == "build-finished"]
        if not ended or not (ended[-1] or found):
            raise ToolError(f"cargo clippy checked nothing for {folder}\n{done.stderr[-3000:]}")
        return found

    with ThreadPoolExecutor() as pool:
        yield from sorted(set().union(*pool.map(lint, jobs)))


def shell_format(files):
    file = ""
    for line in run("shfmt", "-d", *files, ok=(0, 1)).stdout.splitlines():
        if line.startswith("+++ "):
            file = line[4:]
        elif line.startswith("@@ "):
            yield file, f"{line}: run shfmt"


def shellcheck(files):
    for line in in_parts(files, lambda part: run("shellcheck", "-f", "gcc", *part, ok=(0, 1)).stdout).splitlines():
        file, text = line.split(":", 1)
        if file not in files:
            raise ToolError(f"shellcheck can't read its settings\n{line}")
        yield file, f"line {text}"


def powershell(files):
    command = ("pwsh", "-NoProfile", "-File", "tools/check/powershell.ps1")
    read = set()
    for line in in_parts(files, lambda part: run(*command, stdin="\n".join(part)).stdout, parts=4).splitlines():
        file, text = line.split("\t", 1)
        if text:
            yield file, text
        read.add(file)
    if read != set(files):
        raise ToolError(f"PSScriptAnalyzer did not read {sorted(set(files) - read)}")


def c_format(_):
    script = "/opt/clang_format/clang_format_diff.py"
    file = ""
    done = run("python3", "-I", script, "-p1", stdin=Path("/out/changed.diff").read_text(errors="replace"), ok=(0, 1))
    for line in done.stdout.splitlines():
        if line.startswith("+++ "):
            file = line[4:].split("\t")[0]
        elif line.startswith("@@ "):
            yield file, f"{line}: run clang-format on the lines you changed"


def rules(_):
    # When it finds something, it says how much on its error output.
    done = run("ast-grep", "scan", "--json=stream", ok=(0, 1), noise=r"Error: \d+ error\(s\) found in code\.|Help: Scan succeeded .*")
    for line in done.stdout.splitlines():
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
    ("lines", long_files, lambda file: file.endswith(CODE) or is_shell(file)),
    ("copied-lines", copies, ends(*CODE)),
    ("rules", rules, ends(".rs", *C)),
    ("rustfmt", rust_format, ends(".rs")),
    ("clippy", clippy, ends(".rs", "Cargo.toml", "Cargo.lock")),
    ("shfmt", shell_format, is_shell),
    ("shellcheck", shellcheck, is_shell),
    ("powershell", powershell, ends(".ps1", ".psm1")),
    ("clang-format", c_format, ends(*C)),
)


def measure(files, gone):
    """The counts as {(file, check): count}, what to show for each, and the tools that didn't work."""
    counts, texts, errors = {}, {}, []

    def one(check):
        name, work, wants = check
        mine = [file for file in files if wants(file)]
        started = time.monotonic()
        try:
            # Without a file that it names, Rust code no longer builds.
            found = list(work(mine)) if mine or (work is clippy and any(map(wants, gone))) else []
        except ToolError as error:
            errors.append(f"{name}: {error}")
            found = []
        return name, found, time.monotonic() - started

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
    return counts, texts, errors


def read_baseline(errors):
    counts = {}
    path = Path("/repo", BASELINE)
    for line in path.read_text().splitlines() if path.exists() else ():
        if match := re.fullmatch(r"([^\t]+)\t([\w-]+=\d+(?: [\w-]+=\d+)*)", line):
            counts.update({(match[1], check): int(count) for check, count in re.findall(r"([\w-]+)=(\d+)", match[2])})
        elif line and not line.startswith("#"):
            errors.append(f"{BASELINE}: this line is not a path, a tab and check=N: {line!r}")
    return counts


def write_baseline(counts):
    by_file = defaultdict(list)
    for (file, check), count in sorted(counts.items()):
        by_file[file].append(f"{check}={count}")
    head = "# What the checks found in old code. A count may only go down. See tools/check/README.md.\n"
    Path("/out/baseline.txt").write_text(head + "".join(f"{file}\t{' '.join(n)}\n" for file, n in by_file.items()))


def main():
    mode = sys.argv[1]
    names = [name for name in Path("/out/files").read_text().split("\0") if name]
    files = [name for name in names if Path("/repo", name).is_file() and not Path("/repo", name).is_symlink()]
    started = time.monotonic()
    counts, texts, errors = measure(files, set(names) - set(files))
    old = read_baseline(errors)
    # A commit answers for its own files only. A change in one Rust file can break another one, so those all count.
    mine = set(files)
    counts = {key: count for key, count in counts.items() if mode != "staged" or key[0] in mine or key[1] == "clippy"}
    first = mode == "update" and not old
    higher = {} if first else {key: count for key, count in counts.items() if count > old.get(key, 0)}
    for (file, check), count in sorted(higher.items()):
        before = old.get((file, check), LONGEST_FILE if check == "lines" else 0)
        print(f"{file}: {check} is {count}, at most {before} is allowed")
        shown = texts[file, check]
        more = [f"and {len(shown) - SHOWN} more"] if len(shown) > SHOWN else []
        for text in shown[:SHOWN] + more:
            print(f"    {text}")
    for error in errors:
        print(f"error: {error}")
    if higher:
        print(f"FAIL: {len(higher)} counts are too high. Old findings of a file are listed too. Repair the ones you added.")
        for check in sorted({check for _, check in higher} & set(WAYS_OUT)):
            print(f"  {WAYS_OUT[check]}")
    if errors:
        print("FAIL: a tool did not work, so nobody knows if this code is good.")
        return 2
    if higher:
        return 1
    if mode == "update":
        write_baseline(counts)
    lower = 0 if mode == "staged" else sum(counts.get(key, 0) < count for key, count in old.items())
    if lower:
        print(f"{lower} counts went down." + ("" if mode == "update" else " Keep that with: tools/check/check.sh update"))
    print(f"PASS: {len(files)} files in {time.monotonic() - started:.1f} s")
    return 0


sys.exit(main())
