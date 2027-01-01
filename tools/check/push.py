#!/usr/bin/env python3
"""Checks everything that a push makes public, and shows only what is wrong.

Usage: tools/check/push.py [BASE]           the commits of this branch, before a push
       tools/check/push.py --text FILE...   the text of a pull request or an issue. - reads it from standard input
  BASE: the branch that yours goes into. Without it: the base of your open pull request, or else dev of the real project

It looks for bad code (check.sh), an AI as an author, private text, characters outside plain ASCII, and a change of over
700 lines. It never shows the private text itself, because its output can become public too.

Your own list of private words is ~/.config/wob/private-words, one regular expression per line. Another place: WOB_PRIVATE.
Exit codes: 0 nothing is wrong, 1 a problem, 2 a check could not run.
"""

import argparse
import getpass
import os
import re
import socket
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MOST_LINES = 700
WORDS = Path(os.environ.get("WOB_PRIVATE") or Path.home() / ".config/wob/private-words")
# Claude is a first name too, such as in Jean-Claude.
AI = r"(?<![\w.-])(?<!jean )claude|anthropic|codex|openai|chatgpt|gpt-\d|gemini|copilot|cursor(agent)?\b"
AI_AUTHOR = re.compile(rf"^\s*co-authored-by:.*({AI})|generated (with|by) .{{0,3}}({AI})", re.I)
# A home folder, and addresses that only work inside somebody's own network.
HOME = r"(?:/home/|(?<![\w.-])/Users/|\b[A-Za-z]:\\+Users\\+)(?!(?:Public|Default|Shared)\b)[\w-]+(?:\.[\w-]+)*"
ADDRESS = r"(?<![\w.])(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01])|100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7]))(?:\.\d{1,3}){2}(?!\.?\w)"
# Code from other projects stays as it is.
COPIED = re.compile(r"system/[^/]+/libs/")
# The screens of wob draw their lines and bars with these.
DRAWN, DRAWING = "apps/wob/src/ui/", str.maketrans("", "", "\u2500\u2501\u2570")


class CannotCheck(Exception):
    pass


def ask(*args):
    return subprocess.run(["git", "-c", "core.quotePath=false", *args], cwd=ROOT, capture_output=True)


def git(*args, ok=(0,)):
    done = ask(*args)
    if done.returncode not in ok:
        raise CannotCheck(f"git {args[0]} failed: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout


def dev_branch():
    """The name of dev of the real project in this clone."""
    done = subprocess.run([ROOT / "tools/dev.sh"], capture_output=True, text=True)
    if done.returncode:
        raise CannotCheck(f"tools/dev.sh failed: {done.stderr.strip()}")
    return done.stdout.strip()


def lines_of(*args):
    return git(*args).decode(errors="replace").splitlines()


class Private:
    """The private words, each with a name that can be shown."""

    def __init__(self, base):
        self.base, self.public = base, {}
        self.rules = [("a home folder", re.compile(HOME)), ("an address of a private network", re.compile(ADDRESS))]
        email = git("config", "user.email", ok=(0, 1)).decode().strip()
        for name, word in (
            ("your user name", getpass.getuser()),
            ("the name of this computer", socket.gethostname().split(".")[0]),
            ("your e-mail address", "" if "noreply" in email else email),
        ):
            if len(word) > 3:
                self.rules.append((name, re.compile(rf"(?<!\w){re.escape(word)}(?!\w)", re.I)))
        self.words = []
        self.has_list = WORDS.is_file()
        try:
            lines = WORDS.read_text(encoding="utf-8").splitlines() if self.has_list else []
        except UnicodeDecodeError:
            raise CannotCheck("your list of private words is not UTF-8") from None
        for number, line in enumerate(lines, 1):
            if line.strip() and not line.startswith("#"):
                try:
                    self.words.append((f"line {number} of your list of private words", re.compile(line.strip(), re.I)))
                except re.error:
                    raise CannotCheck(f"line {number} of your list of private words is no regular expression") from None

    def is_public(self, text):
        """Such as an example that the project already uses, or a computer with the name "server"."""
        if text not in self.public:
            self.public[text] = ask("grep", "-qiwF", "-e", text, self.base, "--").returncode == 0
        return self.public[text]

    def find(self, text):
        found = [name for name, rule in self.words if rule.search(text)]
        return found + [name for name, rule in self.rules if any(not self.is_public(m[0]) for m in rule.finditer(text))]

    def hide(self, text):
        """The text as it can be shown."""
        return "\n".join("(a line with private text)" if self.find(line) else line for line in text.splitlines())

    def name(self, file):
        return "(a file with a private name)" if self.find(file) else file


def paths(commit, *how):
    """The files that a commit changes. For a merge, only those that neither side had."""
    return [path for path in git("show", "--format=", "--name-only", "--cc", "-z", *how, commit).decode(errors="replace").split("\0") if path]


def binaries(commit):
    changed = set(paths(commit, "--no-renames", "--diff-filter=d"))
    sizes = git("show", "--format=", "--numstat", "--no-renames", "-m", "--first-parent", "-z", commit).decode(errors="replace")
    for entry in sizes.split("\0"):
        if entry.startswith("-\t") and (file := entry.split("\t", 2)[2]) in changed:
            yield file, git("show", f"{commit}:{file}")


def added(commit):
    """Each new line of a commit, as (file, number, text). For a merge, only what neither side had."""
    how = ("--cc", "-U0", "--inter-hunk-context=0", "--no-color", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/")
    file, number, sides = "", 0, 0
    for line in git("show", "--format=", "-M", *how, commit).decode(errors="replace").split("\n"):
        if line.startswith("diff "):
            sides = 0
        elif start := re.match(r"(@@+) .*?\+(\d+)", line):
            sides, number = len(start[1]) - 1, int(start[2])
        elif not sides:
            if line.startswith("+++ "):
                file = line[4:].removeprefix("b/").rstrip("\t")
        elif "-" not in line[:sides] and not line.startswith("\\"):
            if line[:sides] == "+" * sides:
                yield file, number, line[sides:]
            number += 1


def is_ascii(base, file):
    """Whether the file was plain ASCII before. A few have other characters for a reason, and may get more."""
    old = ask("show", f"{base}:{file}")
    return old.returncode != 0 or old.stdout.isascii()


def new_commits(base, head):
    """Without those of dev: they are public, and a branch on top of another one can have newer ones than its base."""
    dev = dev_branch()
    dev = [f"^{dev}"] if ask("rev-parse", "--verify", "--quiet", dev).returncode == 0 else []
    return lines_of("rev-list", "--reverse", f"{base}..{head}", *dev)


def check_texts(base, head, private):
    commits = new_commits(base, head)
    ascii_before = {}
    for commit in commits:
        short = commit[:7]
        author, *message = git("show", "-s", "--format=%an %ae %cn %ce%n%B", commit).decode(errors="replace").splitlines()
        if re.search(AI, author, re.I):
            yield f"commit {short}: an AI is its author"
        for name, rule in private.words:
            if rule.search(author):
                yield f"commit {short}: its author holds {name}"
        for number, line in enumerate(message, 1):
            yield from (f"commit {short}, line {number} of its message: {what}" for what in in_line(line, private))
        for file, number, line in added(commit):
            for what in private.find(line):
                yield f"{private.name(file)}:{number}: {what} (commit {short})"
            plain = line.translate(DRAWING) if file.startswith(DRAWN) else line
            if not plain.isascii() and not COPIED.match(file) and ascii_before.setdefault(file, is_ascii(base, file)):
                yield f"{private.name(file)}:{number}: a character outside plain ASCII (commit {short})"
        for file in paths(commit, "--no-renames", "--diff-filter=A"):
            yield from (f"the name of a file: {what} (commit {short})" for what in private.find(file))
        for file, data in binaries(commit):
            # Windows' programs keep two bytes per character.
            text = data.replace(b"\0", b"").decode("latin-1")
            yield from (f"{private.name(file)}: {what} (commit {short})" for what in private.find(text) if "address of a" not in what)


def in_line(line, private):
    if AI_AUTHOR.search(line):
        yield "an AI as an author"
    if not line.isascii():
        yield "a character outside plain ASCII"
    yield from private.find(line)


def check_code(head):
    try:
        command = [ROOT / "tools/check/check.sh", "commit", head]
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    except OSError as error:
        raise CannotCheck(f"check.sh does not start: {error}") from None
    if done.returncode == 0:
        return []
    said = "\n".join(line for line in done.stdout.splitlines() if not re.fullmatch(r"  [\w-]+: [\d.]+ s", line))
    if done.returncode == 1 and "counts are too high" in said:
        return [f"the code:\n{said}"]
    raise CannotCheck(f"check.sh ended with {done.returncode}\n{said}")


def base_of(branch):
    """The branch that a pull request goes into, or dev."""
    try:
        command = ["gh", "pr", "view", *([branch] if branch else []), "--json", "baseRefName,state", "-q", 'select(.state == "OPEN").baseRefName']
        name = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, timeout=10).stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        name = ""
    return dev_branch() if name in ("", "dev") else f"origin/{name}"


def check_push(head, base, branch):
    if ask("rev-parse", "--verify", "--quiet", f"{base}^{{commit}}").returncode:
        raise CannotCheck(f"there is no branch {base}. Get it with: git fetch origin, or for dev: tools/dev.sh --fetch")
    private = Private(base)
    with ThreadPoolExecutor() as pool:
        code = pool.submit(check_code, head)
        texts = pool.submit(lambda: list(dict.fromkeys(check_texts(base, head, private))))
        try:
            name = [f"the name of the branch: {what}" for what in in_line(branch, private)]
            problems = name + texts.result() + code.result()
        except CannotCheck as error:
            raise CannotCheck(private.hide(str(error))) from None
    numbers = [line.split("\t")[:2] for line in lines_of("diff", "--numstat", f"{base}...{head}")]
    size = sum(int(number) for pair in numbers for number in pair if number != "-")
    if size > MOST_LINES:
        print(f"note: {size} changed lines against {base}, over {MOST_LINES}. Only a useful refactor or many renames may be larger.")
        print("      A branch on top of another one: name that one, as in tools/check/push.py origin/BRANCH")
    tell(problems, private, f"{len(new_commits(base, head))} commits, {size} changed lines against {base}")
    return bool(problems)


def tell(problems, private, good):
    for problem in problems:
        print(private.hide(problem))
    if any("private" in problem or "your" in problem or "home folder" in problem for problem in problems):
        print("A push can't be taken back, so remove private text from each commit that holds it, not only from the last one.")
        print("An example can use a value that the project already has, such as /home/me or 192.168.1.20.")
    if not private.has_list:
        print(f"note: you have no list of private words, so only the usual ones were checked. See tools/check/README.md")
    print(f"FAIL: {len(problems)} problems" if problems else f"PASS: {good}")


def check_files(files):
    private, problems = Private(dev_branch()), []
    for file in files:
        try:
            text = sys.stdin.read() if file == "-" else Path(file).read_text(errors="replace")
        except OSError as error:
            raise CannotCheck(f"can't read {file}: {error.strerror}") from None
        for number, line in enumerate(text.splitlines(), 1):
            problems += [f"{private.name(Path(file).name)}:{number}: {what}" for what in in_line(line, private)]
    tell(problems, private, f"{len(files)} texts")
    return bool(problems)


def pushed():
    """What git gives the hook: the name and the commit here, then the name and the commit there."""
    for line in sys.stdin:
        name, commit, there, _ = line.split()
        if there.startswith("refs/tags/") and commit.strip("0"):
            print("note: this pushes a tag too, and nothing checks it. Only a release makes one.")
        if there.startswith("refs/heads/") and commit.strip("0"):
            branch = there.removeprefix("refs/heads/")
            yield commit, base_of(branch), branch


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("base", nargs="?", metavar="BASE")
    parser.add_argument("--text", nargs="+", metavar="FILE")
    parser.add_argument("--hook", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    # A hook gets settings of Git that belong to one checkout, and check.sh works in another folder.
    for name in ("GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"):
        os.environ.pop(name, None)
    try:
        if args.text:
            return check_files(args.text)
        if args.hook:
            return max([check_push(*branch) for branch in pushed()], default=False)
        branch = git("branch", "--show-current").decode().strip()
        return check_push(git("rev-parse", "HEAD").decode().strip(), args.base or base_of(""), branch)
    except CannotCheck as error:
        print(f"error: {error}\nFAIL: a check could not run, so nobody knows if this is fine.")
        return 2


if __name__ == "__main__":
    sys.exit(int(main()))
