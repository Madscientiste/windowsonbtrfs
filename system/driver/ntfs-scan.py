#!/usr/bin/env python3
"""Scans a Windows image for the text "NTFS", and compares what it finds with system/driver/ntfs-checks.toml.

Usage: system/driver/ntfs-scan.py [IMAGE] [--write] [--index N]

IMAGE is an ISO, an install.wim or .esd, the first piece of a split install.swm, or a folder that
already holds the extracted files. The default is .lab/iso/win11.iso.

--write adds each new file to ntfs-checks.toml as "unreviewed", with the answer "Btrfs". It also
writes the new functions of each changed file. Read the report first: the changes are for a person to check.
The report is printed, and kept in .lab/runs/DATE-ntfs-scan/report.md.
"""

import bisect
import concurrent.futures
import hashlib
import importlib.util
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[2]
DATA = ROOT / "system" / "driver" / "ntfs-checks.toml"
SYSTEM32 = "Windows\\System32"
# The folders whose files the report lists, one by one.
SCANNED = [SYSTEM32, "Windows\\SystemApps", "Program Files", "Program Files (x86)"]
# 32-bit copies of System32: only counted.
COUNTED = ["Windows\\SysWOW64"]
# Installers that carry their program inside, as a cabinet. The scan opens it into a folder of that name.
PAYLOADS = {"Windows\\System32\\OneDriveSetup.exe": "OneDriveSetup.exe payload"}
SCANNED += list(PAYLOADS.values())
SCRIPTS = {".ps1", ".psm1", ".cdxml", ".js", ".vbs", ".cmd", ".bat", ".wsf", ".py"}
SYMBOL_SERVER = "https://msdl.microsoft.com/download/symbols"
UNREVIEWED_HEADER = "\n# Found by system/driver/ntfs-scan.py and not read yet. Each one gets the answer Btrfs until it is.\n"


def lab_dir():
    common = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir"],
                            capture_output=True, text=True, check=True).stdout.strip()
    return pathlib.Path(os.environ.get("LAB") or pathlib.Path(common).parent / ".lab")


# --- Finding the text -------------------------------------------------------------------------

# The ways a name is written. Others, like "ntFS" in "ContentFSystem", are parts of other words or random bytes.
CASES = {"NTFS", "ntfs", "Ntfs"}


def texts_in(data):
    """Each string that holds "ntfs" in any usual letter case: {offset of the string: text}, ASCII and UTF-16."""
    lower = data.lower()
    found = {}
    for needle, width in ((b"n\0t\0f\0s\0", 2), (b"ntfs", 1)):
        at = lower.find(needle)
        while at >= 0:
            if data[at:at + 4 * width:width].decode("latin-1") not in CASES:
                at = lower.find(needle, at + width)
                continue
            start, end = at, at + len(needle)
            printable = (lambda i: 0x20 <= data[i] < 0x7F and data[i + 1] == 0) if width == 2 else \
                        (lambda i: 0x20 <= data[i] < 0x7F)
            while start >= width and printable(start - width):
                start -= width
            while end + width <= len(data) and printable(end):
                end += width
            found.setdefault(start, data[start:end].decode("utf-16-le" if width == 2 else "latin-1"))
            at = lower.find(needle, end)
    return found


# --- Reading a PE file ------------------------------------------------------------------------

def read_pe(data):
    """The parts of a Windows program that the scan needs, or None when it is not one."""
    if data[:2] != b"MZ" or len(data) < 0x40:
        return None
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        return None
    machine, nsec = struct.unpack_from("<HH", data, pe + 4)
    opt_size = struct.unpack_from("<H", data, pe + 20)[0]
    opt = pe + 24
    wide = struct.unpack_from("<H", data, opt)[0] == 0x20B
    base = struct.unpack_from("<Q" if wide else "<I", data, opt + (24 if wide else 28))[0]
    dirs = opt + (112 if wide else 96)
    count = struct.unpack_from("<I", data, dirs - 4)[0]
    directory = lambda i: struct.unpack_from("<II", data, dirs + 8 * i) if i < count else (0, 0)
    sections = []
    for i in range(nsec):
        at = opt + opt_size + 40 * i
        name = data[at:at + 8].rstrip(b"\0").decode("latin-1")
        vsize, rva, raw_size, raw = struct.unpack_from("<IIII", data, at + 8)
        flags = struct.unpack_from("<I", data, at + 36)[0]
        sections.append((name, rva, max(vsize, raw_size), raw, raw_size, flags))
    info = {"machine": machine, "base": base, "sections": sections, "managed": directory(14)[0] != 0}

    def offset(rva):
        for _, start, size, raw, raw_size, _ in sections:
            if start <= rva < start + size and rva - start < raw_size:
                return raw + rva - start
        return None

    def rva_of(off):
        for _, start, _, raw, raw_size, _ in sections:
            if raw <= off < raw + raw_size:
                return start + off - raw
        return None

    info["offset"], info["rva"] = offset, rva_of
    info["code"] = any(flags & 0x20000000 for *_, flags in sections)
    info["pdb"] = None
    debug_rva, debug_size = directory(6)
    at = offset(debug_rva) if debug_rva else None
    for i in range(debug_size // 28 if at is not None else 0):
        kind, raw = struct.unpack_from("<I8xI", data, at + 28 * i + 12)
        if kind == 2 and data[raw:raw + 4] == b"RSDS":
            guid, age = data[raw + 4:raw + 20], struct.unpack_from("<I", data, raw + 20)[0]
            name = data[raw + 24:data.index(b"\0", raw + 24)].decode("latin-1").split("\\")[-1]
            a, b, c = struct.unpack_from("<IHH", guid)
            info["pdb"] = (name, f"{a:08X}{b:04X}{c:04X}{guid[8:].hex().upper()}{age:X}")
    functions = []
    pdata_rva, pdata_size = directory(3)
    at = offset(pdata_rva) if pdata_rva and machine == 0x8664 else None
    for i in range(pdata_size // 12 if at is not None else 0):
        functions.append(struct.unpack_from("<III", data, at + 12 * i))
    info["functions"] = sorted(f for f in functions if f[0] < f[1])
    return info


def references(data, info):
    """{target rva: [rva of each instruction that loads its address]}, for x64 code.

    Looks for lea and mov with an address relative to the instruction (rip), which is how x64 code
    reaches a string or a global."""
    found = {}
    pattern = re.compile(rb"[\x40-\x4f][\x8b\x8d][\x05\x0d\x15\x1d\x25\x2d\x35\x3d]", re.DOTALL)
    for _, start, _, raw, raw_size, flags in info["sections"]:
        if not flags & 0x20000000:
            continue
        code = data[raw:raw + raw_size]
        for m in pattern.finditer(code):
            if m.start() + 7 > len(code):
                break
            disp = struct.unpack_from("<i", code, m.start() + 3)[0]
            found.setdefault(start + m.start() + 7 + disp, []).append(start + m.start())
    return found


def demangle(name):
    """The readable name of a C or C++ public symbol: ?Name@Class@@... gives Class::Name."""
    if not name.startswith("?"):
        return name
    special = {"?0": "{0}", "?1": "~{0}"}
    body = name[1:]
    prefix = None
    if body[:2] in special:
        prefix, body = special[body[:2]], body[2:]
    elif body.startswith("?"):
        return name
    if "?$" in body.split("@@")[0]:
        return name
    parts = body.split("@@")[0].split("@")
    if prefix:
        parts = [prefix.format(parts[0])] + parts
    return "::".join(reversed(parts))


class Names:
    """Names each code address: the function around it, from the public symbols when there are some."""

    def __init__(self, info, symbols):
        self.info = info
        self.symbols = symbols
        self.keys = [rva for rva, _ in symbols]
        self.starts = [f[0] for f in info["functions"]]

    def root(self, rva):
        """The start of the function that holds rva. Follows a cold part of a function back to its main part."""
        funcs, data = self.info["functions"], self.info["data"]
        i = bisect.bisect_right(self.starts, rva) - 1
        if i < 0 or rva >= funcs[i][1]:
            return None
        for _ in range(16):
            begin, _, unwind = funcs[i]
            at = self.info["offset"](unwind & ~1)
            if at is None or not data[at] >> 3 & 0x4:
                return begin
            codes = data[at + 2]
            chained = at + 4 + 2 * (codes + (codes & 1))
            begin = struct.unpack_from("<I", data, chained)[0]
            i = bisect.bisect_left(self.starts, begin)
            if i >= len(funcs) or funcs[i][0] != begin:
                return begin
        return begin

    def name(self, rva):
        start = self.root(rva)
        if start is None:
            start = rva
        i = bisect.bisect_right(self.keys, start) - 1
        if not self.symbols:
            return "unnamed (no public symbols)"
        if i >= 0 and self.keys[i] == start:
            return demangle(self.symbols[i][1])[:160]
        if i >= 0:
            return f"a function after {demangle(self.symbols[i][1])}"[:160]
        return "unnamed"


def users(data, info, symbols, strings):
    """The names of the functions that use each string, as a sorted list."""
    if info["machine"] != 0x8664 or not info["code"]:
        return []
    info["data"] = data
    refs = references(data, info)
    names = Names(info, symbols)
    found = set()
    for off in strings:
        rva = info["rva"](off)
        if rva is None:
            continue
        # A short text compared as a number sits inside the instruction itself, like "NTFS    " in a boot sector.
        if any(start <= rva < start + size and flags & 0x20000000 for _, start, size, _, _, flags in info["sections"]):
            found.add(names.name(rva))
        for at in refs.get(rva, []):
            found.add(names.name(at))
        # A table of pointers to the string: the code then reaches the table, not the string.
        pointer = struct.pack("<Q", info["base"] + rva)
        at = data.find(pointer)
        while at >= 0:
            holder = info["rva"](at)
            if holder is not None:
                i = bisect.bisect_right(names.keys, holder) - 1
                table = names.keys[i] if i >= 0 and holder - names.keys[i] < 0x1000 else holder
                for ref in refs.get(table, []) + (refs.get(holder, []) if holder != table else []):
                    found.add(names.name(ref))
            at = data.find(pointer, at + 8)
    return sorted(found)


# --- Public symbols ---------------------------------------------------------------------------

def load_symbols_module():
    spec = importlib.util.spec_from_file_location("symbols", ROOT / "tools" / "lab" / "debug" / "symbols.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def fetch_pdb(cache, pdb):
    """Downloads a PDB from Microsoft's public symbol server once. None when it has none."""
    name, key = pdb
    path = cache / name / key / name
    missing = path.with_suffix(".missing")
    if path.exists():
        return path
    if missing.exists():
        return None
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        with urllib.request.urlopen(f"{SYMBOL_SERVER}/{name}/{key}/{name}", timeout=300) as answer:
            part = path.with_suffix(".part")
            with open(part, "wb") as out:
                shutil.copyfileobj(answer, out)
            part.rename(path)
            return path
    except urllib.error.HTTPError as e:
        if e.code == 404:
            missing.touch()
        return None
    except (urllib.error.URLError, TimeoutError):
        return None


# --- Walking the image ------------------------------------------------------------------------

def folder_key(folder):
    """The folder as the inventory writes it, without the version numbers that change with each build."""
    parts = []
    for part in folder.split("\\"):
        part = re.sub(r"^(.+?)_\d+(\.\d+){1,3}_[a-z0-9]+_[^_]*_[a-z0-9]{13}$", r"\1", part, flags=re.I)
        part = re.sub(r"^(.+?\.inf)_([a-z0-9]+)_[0-9a-f]{16}$", r"\1_\2", part, flags=re.I)
        part = re.sub(r"^\d+(\.\d+){1,3}$", "VERSION", part)
        parts.append(part)
    return "\\".join(parts)


def scan_file(path, relative):
    """What one file holds: None when it has no text, else its kind, its texts and its strings."""
    try:
        data = path.read_bytes()
    except OSError:
        return None
    if path.suffix.lower() in SCRIPTS:
        # The signature at the end of a script is base64, where any 4 letters can come up.
        data = data.split(b"# SIG # Begin signature block")[0].split("# SIG # Begin signature block".encode("utf-16-le"))[0]
    strings = texts_in(data)
    if not strings:
        return None
    info = read_pe(data)
    suffix = path.suffix.lower()
    if info is None:
        kind = "script" if suffix in SCRIPTS else "data"
    elif info["managed"]:
        kind = ".NET"
    elif not info["code"]:
        kind = "resources"
    else:
        kind = "x64" if info["machine"] == 0x8664 else f"machine {info['machine']:#x}"
    result = {"path": relative, "kind": kind, "texts": sorted(set(t[:80] for t in strings.values())),
              "sha256": hashlib.sha256(data).hexdigest(), "pdb": info["pdb"] if info else None}
    if kind == "script":
        lines = data.decode("utf-8", "replace").replace("\0", "").splitlines()
        result["functions"] = sorted({l.strip()[:100] for l in lines if "ntfs" in l.lower()})
    return result


def walk(root):
    """Every file under the scanned and counted folders: (path, path inside Windows)."""
    for folder in SCANNED + COUNTED:
        top = root / folder.replace("\\", "/")
        if not top.is_dir():
            continue
        for dirpath, _, files in os.walk(top):
            for name in files:
                path = pathlib.Path(dirpath) / name
                if path.is_file() and not path.is_symlink():
                    yield path, str(path.relative_to(root)).replace("/", "\\")


def name_functions(found, root, cache):
    """Adds the functions that use the text to each x64 program found, with Microsoft's public symbols."""
    symbols_module = load_symbols_module()
    programs = [f for f in found if f["kind"] == "x64"]
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        pdbs = list(pool.map(lambda f: fetch_pdb(cache, f["pdb"]) if f["pdb"] else None, programs))
    for file, pdb in zip(programs, pdbs):
        data = (root / file["path"].replace("\\", "/")).read_bytes()
        info = read_pe(data)
        symbols = []
        if pdb:
            try:
                symbols, _ = symbols_module.load(data, pdb.read_bytes())
            except (struct.error, ValueError, IndexError):
                symbols = []
        file["symbols"] = bool(symbols)
        file["functions"] = users(data, info, symbols, texts_in(data))


def open_payloads(root):
    """Unpacks the cabinet inside each installer of PAYLOADS, once. Returns the installers it could not open."""
    closed = []
    for installer, folder in PAYLOADS.items():
        path, into = root / installer.replace("\\", "/"), root / folder
        if not path.exists() or (into / ".done").exists():
            continue
        data = path.read_bytes()
        at = data.find(b"MSCF\0\0\0\0")
        if at < 0 or not shutil.which("cabextract"):
            closed.append(installer)
            continue
        into.mkdir(exist_ok=True)
        cab = into / "payload.cab"
        cab.write_bytes(data[at:at + struct.unpack_from("<I", data, at + 8)[0]])
        run("cabextract", "-q", "-d", str(into), str(cab), stdout=subprocess.DEVNULL)
        cab.unlink()
        (into / ".done").touch()
    return closed


def scan(root, cache, workers=None):
    """Scans an extracted image. Returns the files of the scanned folders, and the count per counted folder."""
    closed = open_payloads(root)
    if closed:
        print(f"warning: could not open {', '.join(closed)} (cabextract is missing?)", file=sys.stderr)
    jobs = list(walk(root))
    with concurrent.futures.ProcessPoolExecutor(workers) as pool:
        results = list(pool.map(scan_file, [p for p, _ in jobs], [r for _, r in jobs], chunksize=64))
    found, counted = [], {folder: 0 for folder in COUNTED}
    for (_, relative), result in zip(jobs, results):
        if result is None:
            continue
        counter = next((c for c in COUNTED if relative.lower().startswith(c.lower() + "\\")), None)
        if counter:
            counted[counter] += 1
        else:
            found.append(result)
    found = drop_copies(found)
    name_functions(found, root, cache)
    return found, counted


def drop_copies(found):
    """Keeps one of several copies of the same file, the one in the shortest folder."""
    best = {}
    for file in sorted(found, key=lambda f: (len(f["path"]), f["path"].lower())):
        name = file["path"].rsplit("\\", 1)[-1].lower()
        best.setdefault((name, file["sha256"]), file)
    for file in found:
        name = file["path"].rsplit("\\", 1)[-1].lower()
        keep = best[(name, file["sha256"])]
        keep["copies"] = keep.get("copies", 0) + (keep is not file)
    return sorted(best.values(), key=lambda f: f["path"].lower())


# --- Comparing with the inventory -------------------------------------------------------------

def key(folder, name):
    return f"{folder_key(folder)}\\{name}".lower()


def entry_key(entry):
    return key(entry.get("folder", SYSTEM32), entry["name"])


def file_key(file):
    folder, name = file["path"].rsplit("\\", 1)
    return key(folder, name)


def short(function):
    """A function as the inventory writes it, without the note in brackets."""
    return re.sub(r" \([^()]*\)$", "", function).strip()


LISTED = {"x64", "script", ".NET"}


def compare(found, entries):
    """Files added, gone, and changed, between a scan and the inventory."""
    inventory = {entry_key(e): e for e in entries}
    files = {file_key(f): f for f in found if f["kind"] in LISTED or file_key(f) in inventory}
    added = [files[k] for k in sorted(files.keys() - inventory.keys())]
    # An entry found by reading the code, like a check of Filter Manager's type number, has no text to find.
    gone = [inventory[k] for k in sorted(inventory.keys() - files.keys()) if "found_by" not in inventory[k]]
    changed, not_compared = [], []
    for k in sorted(files.keys() & inventory.keys()):
        file, entry = files[k], inventory[k]
        if file["kind"] == "x64" and not file.get("symbols"):
            not_compared.append(file)
            continue
        old, new = {short(f) for f in entry["functions"]}, set(file.get("functions", []))
        if old != new:
            changed.append((file, sorted(new - old), sorted(old - new)))
    unreviewed = [e for e in entries if e.get("category") == "unreviewed"]
    return {"added": added, "gone": gone, "changed": changed, "not_compared": not_compared, "unreviewed": unreviewed}


def report(diff, found, counted, build):
    lines = [f"# Scan for the text NTFS, Windows {build}", ""]
    kinds = {}
    for file in found:
        kinds[file["kind"]] = kinds.get(file["kind"], 0) + 1
    lines.append("Files with the text, by kind: " + ", ".join(f"{n} {k}" for k, n in sorted(kinds.items())) + ".")
    for folder, n in counted.items():
        lines.append(f"Files with the text in {folder}, only counted: {n}.")
    lines.append(f"Listed below: programs, .NET programs and scripts. Resource and data files are only counted.")
    lines += ["", f"## Files added: {len(diff['added'])}", ""]
    for file in diff["added"]:
        functions = ", ".join(file.get("functions", [])) or "none found"
        lines.append(f"- **{file['path']}** ({file['kind']}): {functions}. Texts: {', '.join(file['texts'][:6])}")
    lines += ["", f"## Files gone: {len(diff['gone'])}", ""]
    for entry in diff["gone"]:
        lines.append(f"- **{entry.get('folder', SYSTEM32)}\\{entry['name']}**, answer {entry['answer']}")
    lines += ["", f"## Files whose functions changed: {len(diff['changed'])}", ""]
    for file, new, old in diff["changed"]:
        lines.append(f"- **{file['path']}**: new {', '.join(new) or 'none'}; gone {', '.join(old) or 'none'}")
    lines += ["", f"## Not compared, no public symbols: {len(diff['not_compared'])}", ""]
    lines += [f"- {file['path']}" for file in diff["not_compared"]]
    lines += ["", f"## Not reviewed yet: {len(diff['unreviewed'])}", ""]
    lines.append("Each one gets the answer Btrfs until someone reads it and fills in the entry.")
    lines += [f"- {e.get('folder', SYSTEM32)}\\{e['name']}" for e in diff["unreviewed"]]
    return "\n".join(lines) + "\n"


def toml_value(value):
    if isinstance(value, list):
        return "[" + ", ".join(toml_value(v) for v in value) + "]"
    return json.dumps(value, ensure_ascii=True)


def unreviewed_entry(file, build):
    folder, name = file["path"].rsplit("\\", 1)
    fields = {"name": name, "folder": folder_key(folder), "functions": file.get("functions", []),
              "texts": file["texts"][:10], "kind": file["kind"], "category": "unreviewed", "answer": "Btrfs",
              "seen_on": build}
    return "\n[[file]]\n" + "".join(f"{k} = {toml_value(v)}\n" for k, v in fields.items())


def refresh(text, entry, functions):
    """Writes the scan's functions into an entry. Keeps the notes of the functions that are still there."""
    kept = [f for f in entry["functions"] if short(f) in functions]
    known = {short(f) for f in kept}
    value = toml_value(kept + [f for f in functions if f not in known])
    pattern = r"^\[\[file\]\]\nname = " + re.escape(json.dumps(entry["name"])) + r"\n"
    folder = f"folder = {json.dumps(entry.get('folder', ''))}\n"
    head = next(m for m in re.finditer(pattern, text, re.M)
                if text.startswith(folder, m.end()) == ("folder" in entry))
    line = re.compile(r"^functions = .*$", re.M).search(text, head.end())
    return text[:line.start()] + f"functions = {value}" + text[line.end():]


def write(diff, build, entries, path=DATA):
    """Adds the new files as unreviewed, and writes the new functions of the changed ones."""
    text = path.read_text(encoding="utf-8")
    inventory = {entry_key(e): e for e in entries}
    for file, _, _ in diff["changed"]:
        text = refresh(text, inventory[file_key(file)], file.get("functions", []))
    if not diff["added"]:
        path.write_text(text, encoding="utf-8")
        return
    if UNREVIEWED_HEADER not in text:
        text = text.rstrip("\n") + "\n" + UNREVIEWED_HEADER
    text += "".join(unreviewed_entry(f, build) for f in diff["added"])
    path.write_text(text, encoding="utf-8")


# --- Getting the files out of an image --------------------------------------------------------

def run(*command, **options):
    return subprocess.run(command, check=True, **options)


def from_iso(iso, into):
    """Copies the install image out of an ISO. Returns the path of its first piece."""
    if shutil.which("7z"):
        listing = run("7z", "l", "-ba", str(iso), "sources/install*", capture_output=True, text=True).stdout
        names = [line.split()[-1] for line in listing.splitlines() if line.strip()]
        run("7z", "e", "-y", f"-o{into}", str(iso), "sources/install*", stdout=subprocess.DEVNULL)
    elif shutil.which("osirrox"):
        listing = run("xorriso", "-indev", str(iso), "-ls", "/sources/", stdout=subprocess.PIPE, text=True,
                      stderr=subprocess.DEVNULL).stdout
        names = [n.strip("'") for n in listing.split() if re.fullmatch(r"'?install\d*\.(wim|esd|swm)'?", n, re.I)]
        args = []
        for name in names:
            args += ["-extract", f"/sources/{name}", str(into / name)]
        run("osirrox", "-indev", str(iso), *args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        sys.exit("error: an ISO needs 7z or osirrox (xorriso). Or give the install.wim itself.")
    names = sorted(pathlib.Path(n).name for n in names)
    if not names:
        sys.exit(f"error: no sources/install.wim, .esd or .swm in {iso}")
    first = next(n for n in names if re.fullmatch(r"install\.(wim|esd|swm)", n, re.I))
    return into / first


def pick_index(wim):
    """The Pro edition when the image has several, else the first."""
    info = run("wimlib-imagex", "info", str(wim), capture_output=True, text=True).stdout
    for block in info.split("\nIndex:")[1:]:
        if re.search(r"^Edition ID:\s+Professional$", block, re.M):
            return int(block.split()[0])
    return 1


def extract(wim, index, into):
    if not shutil.which("wimlib-imagex"):
        sys.exit("error: wimlib-imagex is missing (Arch and Ubuntu: wimlib, wimtools)")
    ref = [f"--ref={wim.parent / 'install*.swm'}"] if wim.suffix.lower() == ".swm" else []
    paths = ["/" + p.replace("\\", "/") for p in SCANNED + COUNTED]
    run("wimlib-imagex", "extract", str(wim), str(index or pick_index(wim)), *paths, *ref, f"--dest-dir={into}",
        "--preserve-dir-structure", "--no-acls", "--no-attributes", "--nullglob", stdout=subprocess.DEVNULL)


def prepare(image, cache, index):
    """The folder that holds the extracted files of IMAGE. Kept in the cache for the next scan."""
    image = image.resolve()
    if image.is_dir():
        return image
    stat = image.stat()
    root = cache / f"{image.stem}-{stat.st_size}-{int(stat.st_mtime)}-{index or 0}"
    if (root / ".done").exists():
        return root
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temp:
        wim = from_iso(image, pathlib.Path(temp)) if image.suffix.lower() == ".iso" else image
        print(f"Extracting {wim.name} into {root}", file=sys.stderr)
        extract(wim, index, root)
        info = run("wimlib-imagex", "info", str(wim), str(index or pick_index(wim)), capture_output=True, text=True).stdout
        fields = dict(re.findall(r"^(Major Version|Minor Version|Build):\s+(\d+)$", info, re.M))
        (root / ".build").write_text(f"{fields['Major Version']}.{fields['Minor Version']}.{fields['Build']}")
    (root / ".done").touch()
    return root


def version(root):
    """The build of the image, as 10.0.26300. A folder without the image's own number gets the kernel's."""
    if (root / ".build").exists():
        return (root / ".build").read_text().strip()
    kernel = root / "Windows" / "System32" / "ntoskrnl.exe"
    if not kernel.exists():
        return "unknown"
    data = kernel.read_bytes()
    at = data.find(b"\xbd\x04\xef\xfe")
    if at < 0:
        return "unknown"
    ms, ls = struct.unpack_from("<II", data, at + 8)
    return f"{ms >> 16}.{ms & 0xFFFF}.{ls >> 16}"


def main(argv):
    args = [a for a in argv if not a.startswith("--")]
    index = None
    if "--index" in argv:
        index = int(argv[argv.index("--index") + 1])
        args.remove(str(index))
    if len(args) > 1 or "--help" in argv or "-h" in argv:
        sys.exit(__doc__)
    lab = lab_dir()
    image = pathlib.Path(args[0]) if args else lab / "iso" / "win11.iso"
    if not image.exists():
        sys.exit(f"error: {image} does not exist")
    cache = lab / "cache" / "ntfs-scan"
    cache.mkdir(parents=True, exist_ok=True)
    root = prepare(image, cache, index)
    build = version(root)
    print(f"Scanning {root}, Windows {build}", file=sys.stderr)
    found, counted = scan(root, lab / "cache" / "symbols")
    entries = tomllib.loads(DATA.read_text(encoding="utf-8"))["file"]
    diff = compare(found, entries)
    text = report(diff, found, counted, build)
    out = lab / "runs" / f"{time.strftime('%Y%m%d-%H%M%S')}-ntfs-scan"
    out.mkdir(parents=True)
    (out / "report.md").write_text(text)
    (out / "found.json").write_text(json.dumps(found, indent=1))
    print(text)
    print(f"Report: {out / 'report.md'}", file=sys.stderr)
    if "--write" in argv:
        write(diff, build, entries)
        print(f"{DATA}: {len(diff['added'])} unreviewed files added, {len(diff['changed'])} changed",
              file=sys.stderr)
    # A file found and not in the inventory, or gone from Windows, needs a person.
    return 1 if diff["added"] or diff["gone"] or diff["changed"] else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
