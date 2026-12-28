#!/usr/bin/env python3
"""Checks system/driver/ntfs-checks.toml, and makes the driver's list and the lab's tests from it.

Usage: system/driver/ntfs-checks.py check    says what is wrong or untested
       system/driver/ntfs-checks.py header   the C list of files that must get the name "NTFS"
       system/driver/ntfs-checks.py tests    the PowerShell checks, for tests/ntfs-checks
"""

import pathlib
import sys
import tomllib

DATA = pathlib.Path(__file__).with_suffix(".toml")
TEXTS = {"name", "why", "evidence", "seen_on", "breaks", "test_command", "test_expect"}
CHOICES = {
    "category": {"needs-feature", "raw-disk", "name-only", "text-only", "unreviewed"},
    "answer": {"NTFS", "Btrfs", "any"},
}
OPTIONAL = {"check", "untested", "folder", "texts", "kind", "found_by"}
# An entry that system/driver/ntfs-scan.py added, and nobody read yet.
UNREVIEWED = {"name", "functions", "category", "answer", "seen_on"}
SYSTEM32 = "Windows\\System32"


def problems(files):
    seen = set()
    for file in files:
        name = file.get("name", "an entry without a name")
        folder = file.get("folder", SYSTEM32)
        unreviewed = file.get("category") == "unreviewed"
        needed = UNREVIEWED if unreviewed else TEXTS | CHOICES.keys() | {"functions"}
        for field in sorted(needed - file.keys()):
            yield f"{name}: {field} is missing"
        for field in sorted(file.keys() - needed - OPTIONAL - (TEXTS if unreviewed else set())):
            yield f"{name}: unknown field {field}"
        for field, allowed in CHOICES.items():
            if field in file and file[field] not in allowed:
                yield f"{name}: {field} is {file[field]!r}, not one of {', '.join(sorted(allowed))}"
        if unreviewed and file.get("answer") != "Btrfs":
            yield f"{name}: nobody read it yet, so its answer must be Btrfs"
        if file.get("answer") == "NTFS" and folder.lower() != SYSTEM32.lower():
            yield f"{name}: the driver gives NTFS only to files in System32, and this one is in {folder}"
        if f"{folder}\\{name}".lower() in seen:
            yield f"{name}: listed twice"
        seen.add(f"{folder}\\{name}".lower())
        if not name.isascii() or set(name) & set('\\/"'):
            yield f"{name}: not a plain file name"
        if file.get("answer") == "NTFS" and not ("check" in file) ^ ("untested" in file):
            yield f"{name}: gets the name NTFS, so it needs either a check, or untested with the reason"


def header(files):
    rows = ",\n".join(f'    RTL_CONSTANT_STRING(L"{f["name"]}")' for f in files if f["answer"] == "NTFS")
    return f"// Made by system/driver/ntfs-checks.py from ntfs-checks.toml.\nstatic const UNICODE_STRING needs_ntfs[] = {{\n{rows}\n}};"


def tests(files):
    return "\n".join(f"Check '{f['name']}' {{\n{f['check'].strip()}\n}}" for f in files if "check" in f)


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("check", "header", "tests"):
        sys.exit(__doc__)
    files = tomllib.loads(DATA.read_text(encoding="utf-8"))["file"]
    wrong = list(problems(files))
    if wrong:
        sys.exit("\n".join(f"error: {line}" for line in wrong))
    if sys.argv[1] == "header":
        print(header(files))
    elif sys.argv[1] == "tests":
        print(tests(files))
    else:
        checked = sum("check" in f for f in files)
        unreviewed = sum(f["category"] == "unreviewed" for f in files)
        print(f"{len(files)} files, {sum(f['answer'] == 'NTFS' for f in files)} get the name NTFS, {checked} have a check, "
              f"{unreviewed} not reviewed yet")
        for file in files:
            if "untested" in file:
                print(f"  {file['name']} is untested: {file['untested']}")


if __name__ == "__main__":
    main()
