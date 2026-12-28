"""Unit tests of system/driver/ntfs-scan.py, on small made-up Windows programs."""

import importlib.util
import pathlib
import struct
import sys
import tempfile
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


scan = load("ntfs_scan", "system/driver/ntfs-scan.py")
checks = load("ntfs_checks", "system/driver/ntfs-checks.py")

BASE = 0x140000000
TEXT, RDATA, PDATA = 0x1000, 0x2000, 0x3000


def lea(at, target):
    """lea rdx, [rip+target] at rva `at`: 7 bytes."""
    return b"\x48\x8d\x15" + struct.pack("<i", target - (at + 7))


def program():
    """A tiny x64 program with three functions.

    CheckVolume loads L"NTFS". UseTable loads a table that points to "Ntfs.sys". Boot compares a
    number that reads "NTFS    ". The text "nTFs" is noise and must be ignored."""
    text = bytearray(b"\xcc" * 0x200)
    text[0x00:0x07] = lea(TEXT + 0x00, RDATA + 0x00)
    text[0x07] = 0xC3
    text[0x20:0x27] = lea(TEXT + 0x20, RDATA + 0x100)
    text[0x27] = 0xC3
    text[0x40:0x4A] = b"\x48\xb8NTFS    "
    text[0x4A] = 0xC3
    rdata = bytearray(0x200)
    rdata[0x00:0x0A] = "NTFS".encode("utf-16-le") + b"\0\0"
    rdata[0x40:0x49] = b"Ntfs.sys\0"
    rdata[0x80:0x85] = b"nTFs\0"
    rdata[0x100:0x108] = struct.pack("<Q", BASE + RDATA + 0x40)
    rdata[0x180:0x184] = b"\x01\0\0\0"
    pdata = bytearray(0x200)
    for i, (begin, end) in enumerate([(0x1000, 0x1008), (0x1020, 0x1028), (0x1040, 0x104B)]):
        struct.pack_into("<III", pdata, 12 * i, begin, end, RDATA + 0x180)

    headers = bytearray(0x400)
    headers[0:2] = b"MZ"
    struct.pack_into("<I", headers, 0x3C, 0x40)
    headers[0x40:0x44] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", headers, 0x44, 0x8664, 3, 0, 0, 0, 0xF0, 0x22)
    opt = 0x58
    struct.pack_into("<H", headers, opt, 0x20B)
    struct.pack_into("<Q", headers, opt + 24, BASE)
    struct.pack_into("<I", headers, opt + 108, 16)
    struct.pack_into("<II", headers, opt + 112 + 8 * 3, PDATA, 36)
    for i, (name, rva, flags) in enumerate([(b".text", TEXT, 0x60000020), (b".rdata", RDATA, 0x40000040),
                                            (b".pdata", PDATA, 0x40000040)]):
        at = opt + 0xF0 + 40 * i
        headers[at:at + 8] = name.ljust(8, b"\0")
        struct.pack_into("<IIII", headers, at + 8, 0x200, rva, 0x200, 0x400 + 0x200 * i)
        struct.pack_into("<I", headers, at + 36, flags)
    return bytes(headers + text + rdata + pdata)


SYMBOLS = [(0x1000, "?CheckVolume@Policy@@YAHXZ"), (0x1020, "UseTable"), (0x1040, "Boot")]


class Finding(unittest.TestCase):
    def test_texts_in_both_widths_and_usual_cases(self):
        texts = set(scan.texts_in(program()).values())
        self.assertIn("NTFS", texts)
        self.assertIn("Ntfs.sys", texts)
        self.assertNotIn("nTFs", texts)

    def test_functions_that_use_the_text(self):
        data = program()
        info = scan.read_pe(data)
        self.assertEqual(scan.users(data, info, SYMBOLS, scan.texts_in(data)),
                         ["Boot", "Policy::CheckVolume", "UseTable"])

    def test_without_symbols(self):
        data = program()
        self.assertEqual(scan.users(data, scan.read_pe(data), [], scan.texts_in(data)), ["unnamed (no public symbols)"])

    def test_versions_leave_folder_names(self):
        self.assertEqual(scan.folder_key("Program Files\\WindowsApps\\Microsoft.WindowsNotepad_11.2410.21.0_x64__8wekyb3d8bbwe"),
                         "Program Files\\WindowsApps\\Microsoft.WindowsNotepad")
        self.assertEqual(scan.folder_key("Windows\\System32\\DriverStore\\FileRepository\\netkvm.inf_amd64_0123456789abcdef"),
                         "Windows\\System32\\DriverStore\\FileRepository\\netkvm.inf_amd64")
        self.assertEqual(scan.folder_key("Program Files (x86)\\Microsoft\\EdgeCore\\158.0.4370.61"),
                         "Program Files (x86)\\Microsoft\\EdgeCore\\VERSION")

    def test_scan_of_a_folder(self):
        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            for folder, name, data in [("Windows/System32", "policy.dll", program()),
                                       ("Windows/System32/drivers", "policy.dll", program()),
                                       ("Windows/System32", "quiet.dll", b"MZ nothing here"),
                                       ("Windows/SysWOW64", "policy.dll", program()),
                                       ("Program Files/Tool", "check.ps1", b"if ($v.FileSystem -ne 'NTFS') { exit }\n")]:
                (root / folder).mkdir(parents=True, exist_ok=True)
                (root / folder / name).write_bytes(data)
            found, counted = scan.scan(root, root / "symbols", workers=1)
        self.assertEqual(counted, {"Windows\\SysWOW64": 1})
        self.assertEqual([f["path"] for f in found], ["Program Files\\Tool\\check.ps1", "Windows\\System32\\policy.dll"])
        self.assertEqual(found[0]["functions"], ["if ($v.FileSystem -ne 'NTFS') { exit }"])
        self.assertEqual(found[1]["copies"], 1)


def entry(name, functions, **fields):
    base = {"name": name, "functions": functions, "category": "name-only", "answer": "NTFS", "why": "w",
            "evidence": "code", "seen_on": "10.0.1", "breaks": "b", "test_command": "c", "test_expect": "e",
            "check": "c"}
    return base | fields


def found_file(path, functions):
    return {"path": path, "kind": "x64", "texts": ["NTFS"], "functions": functions, "symbols": True}


class Comparing(unittest.TestCase):
    entries = [entry("policy.dll", ["Policy::CheckVolume (called by Open)"]),
               entry("same.dll", ["Same"], answer="Btrfs"),
               entry("old.dll", ["Old"], answer="Btrfs"),
               entry("typed.sys", [], answer="Btrfs", folder="Windows\\System32\\drivers", found_by="reading")]
    found = [found_file("Windows\\System32\\policy.dll", ["Policy::CheckVolume", "Policy::New"]),
             found_file("Windows\\System32\\same.dll", ["Same"]),
             found_file("Windows\\System32\\drivers\\new.sys", ["NewCheck"])]

    def test_added_gone_changed(self):
        diff = scan.compare(self.found, self.entries)
        self.assertEqual([f["path"] for f in diff["added"]], ["Windows\\System32\\drivers\\new.sys"])
        self.assertEqual([e["name"] for e in diff["gone"]], ["old.dll"])
        self.assertEqual([(f["path"], new, old) for f, new, old in diff["changed"]],
                         [("Windows\\System32\\policy.dll", ["Policy::New"], [])])

    def test_write_adds_unreviewed_files_that_never_get_ntfs(self):
        with tempfile.TemporaryDirectory() as temp:
            path = pathlib.Path(temp) / "inventory.toml"
            path.write_text("".join(f'\n[[file]]\nname = "{e["name"]}"\nfunctions = {scan.toml_value(e["functions"])}\n'
                                    for e in self.entries))
            scan.write(scan.compare(self.found, self.entries), "10.0.2", self.entries, path)
            files = tomllib.loads(path.read_text())["file"]
        new = files[-1]
        self.assertEqual((new["name"], new["folder"], new["category"], new["answer"]),
                         ("new.sys", "Windows\\System32\\drivers", "unreviewed", "Btrfs"))
        self.assertEqual(files[0]["functions"], ["Policy::CheckVolume (called by Open)", "Policy::New"])
        self.assertEqual(list(checks.problems([new])), [])
        self.assertNotIn("new.sys", checks.header([new]))

    def test_unreviewed_file_with_ntfs_is_refused(self):
        wrong = {"name": "new.sys", "folder": "Windows\\System32\\drivers", "functions": [], "category": "unreviewed",
                 "answer": "NTFS", "seen_on": "10.0.2"}
        found = list(checks.problems([wrong]))
        self.assertIn("new.sys: nobody read it yet, so its answer must be Btrfs", found)
        self.assertIn("new.sys: the driver gives NTFS only to files in System32, and this one is in "
                      "Windows\\System32\\drivers", found)


if __name__ == "__main__":
    sys.exit(not unittest.main(exit=False, verbosity=1).result.wasSuccessful())
