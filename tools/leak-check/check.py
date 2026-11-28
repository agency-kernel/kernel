#!/usr/bin/env python3
"""Refuse text that must never enter this repo: names of real customers, employers or private hosts, and local
absolute paths.

The forbidden words are stored only as sha256 hashes (terms.sha256), so this file and the list never contain them.
Text is split into lower-case words on anything that is not a letter or digit, and each word is hashed and looked up.

Usage:
  check.py --staged            added lines of the staged diff (pre-commit hook)
  check.py --range A...B       added lines between two refs (CI on a pull request)
  check.py --tree              every tracked file (CI on main)
  check.py --hash WORD         print the hash line for a new forbidden word
  check.py --selftest          prove the check fails on planted text
Exit 0 = clean, 1 = hit (each hit names the file and line, never the word), 2 = usage error.
"""
import hashlib
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORD = re.compile(r"[a-z0-9]+")
# Local absolute paths of a developer machine. Container paths (/home/user, /root, /workspace) are not personal.
LOCAL_PATH = re.compile(r"/Users/[A-Za-z]")
SKIP_SUFFIXES = (".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".woff", ".woff2", ".lock")
SKIP_FILES = {"tools/leak-check/terms.sha256"}


def load_hashes():
    out = set()
    for line in (HERE / "terms.sha256").read_text().splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            out.add(line)
    return out


def h(word):
    return hashlib.sha256(word.encode()).hexdigest()


def scan_line(text, hashes):
    reasons = []
    if any(h(w) in hashes for w in WORD.findall(text.lower())):
        reasons.append("forbidden name")
    if LOCAL_PATH.search(text):
        reasons.append("local absolute path")
    return reasons


def skip(path):
    return path in SKIP_FILES or path.endswith(SKIP_SUFFIXES)


def added_lines(diff_args):
    diff = subprocess.run(["git", "diff", "--no-color", "-U0", *diff_args], capture_output=True, text=True, check=True).stdout
    path, line_no = None, 0
    for raw in diff.splitlines():
        if raw.startswith("+++ "):
            path = raw[6:] if raw.startswith("+++ b/") else None
        elif raw.startswith("@@"):
            m = re.search(r"\+(\d+)", raw)
            line_no = int(m.group(1)) if m else 0
        elif raw.startswith("+") and path:
            yield path, line_no, raw[1:]
            line_no += 1
    # File names count too: a new file named after a customer is a leak.
    names = subprocess.run(["git", "diff", "--name-only", "--diff-filter=AR", *diff_args], capture_output=True, text=True, check=True).stdout
    for name in names.splitlines():
        yield name, 0, name


def tree_lines():
    files = subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.splitlines()
    for path in files:
        yield path, 0, path
        if skip(path):
            continue
        try:
            text = Path(path).read_text(errors="ignore")
        except (IsADirectoryError, FileNotFoundError):
            continue
        for i, line in enumerate(text.splitlines(), 1):
            yield path, i, line


def run(lines, hashes):
    hits = 0
    for path, no, text in lines:
        if skip(path):
            continue
        for reason in scan_line(text, hashes):
            hits += 1
            print(f"leak-check: {path}:{no}: {reason}")
    if hits:
        print(f"leak-check: {hits} hit(s). Remove them, or describe the thing generically (\"a customer\", \"a local run\").")
    return 1 if hits else 0


def selftest(hashes):
    planted = sorted(hashes)[0]
    fake = {planted, h("plantedword")}
    assert scan_line("see Plantedword-backend/src", fake) == ["forbidden name"], "word inside a compound name"
    assert scan_line("path /" + "Users/someone/x", fake) == ["local absolute path"]
    assert scan_line("plain generic text", fake) == []
    assert scan_line("/home/user/repo", fake) == []
    print("leak-check selftest: ok")
    return 0


def main(argv):
    hashes = load_hashes()
    if not argv:
        print(__doc__)
        return 2
    if argv[0] == "--hash" and len(argv) == 2:
        print(h(argv[1].lower()))
        return 0
    if argv[0] == "--selftest":
        return selftest(hashes)
    if argv[0] == "--staged":
        return run(added_lines(["--cached"]), hashes)
    if argv[0] == "--range" and len(argv) == 2:
        return run(added_lines([argv[1]]), hashes)
    if argv[0] == "--tree":
        return run(tree_lines(), hashes)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
