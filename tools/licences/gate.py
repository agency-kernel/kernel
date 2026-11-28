#!/usr/bin/env python3
"""Licence gate (docs/licences.md, lesson H12, guard GO11).

Fails when any third-party dependency has a licence outside the allow-list in deny.toml and has no explicit
exception with a reason that points to docs/licences.md.

Checks, in order:
  1. Every exception in deny.toml and tools/licences/gate.toml carries a reason naming docs/licences.md.
  2. Coverage: every tracked Cargo.toml and package.json is covered by a lockfile (a workspace with a Cargo.lock,
     a package-lock.json in its directory or an ancestor lock that lists it as a workspace), or is listed under
     [[uncovered]] in gate.toml with a reason. A new project without a lockfile cannot slip past the gate.
  3. Rust: `cargo deny check licenses` for each tracked Cargo.lock, with the repository's deny.toml.
  4. npm: every package in each tracked package-lock.json, from the licence recorded in the lockfile
     (the package's own metadata), evaluated as an SPDX expression against the same allow-list.
  5. API-only services (ADR 006, [[api_only]] in gate.toml): an AGPL service is run as its official, unmodified
     image and reached through its API only. Fails on a vendored, forked or patched copy, a source dependency, a
     derived or self-built image, and on AGPL licence text or SPDX headers in tracked non-document files.
  6. GitHub Actions: every action or reusable workflow a tracked workflow or action names in `uses:` (other than a
     local `./` path) is listed under [[actions]] in gate.toml with its licence, evaluated against the same allow-list,
     or `own = true` for this organisation's own repositories. An action is code our CI runs; an unlisted or
     copyleft one fails (Swatinem/rust-cache, LGPL-3.0, was in use unnoticed: docs/lessons.d/ci-minutes.md).

Usage: tools/licences/gate.py [--repo DIR] [--skip-cargo] [--skip-npm] [--api-only | --skip-api-only]
  --api-only runs checks 5 and 6 only (no cargo, seconds: ci.yml runs it on every change).
Standard library only (Python 3.11+); needs git, and cargo-deny unless --skip-cargo.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

REGISTER = "docs/licences.md"
GATE_CONFIG = "tools/licences/gate.toml"


class Report:
    def __init__(self) -> None:
        self.errors: list[str] = []
        self.warnings: list[str] = []

    def error(self, msg: str) -> None:
        self.errors.append(msg)
        print(f"FAIL  {msg}")

    def warn(self, msg: str) -> None:
        self.warnings.append(msg)
        print(f"warn  {msg}")


def tracked(repo: Path, names: set[str]) -> list[str]:
    out = subprocess.run(["git", "-C", str(repo), "ls-files", "-z"], check=True, capture_output=True).stdout
    files = [f for f in out.decode().split("\0") if f]
    return sorted(f for f in files if os.path.basename(f) in names and "node_modules/" not in f)


# ---------------------------------------------------------------- 1. exception reasons

def check_deny_reasons(deny_path: Path, rep: Report) -> None:
    text = deny_path.read_text()
    parsed = tomllib.loads(text)
    exceptions = parsed.get("licenses", {}).get("exceptions", [])
    lines = text.splitlines()
    headers = [i for i, l in enumerate(lines) if l.strip() == "[[licenses.exceptions]]"]
    if len(headers) != len(exceptions):
        rep.error("deny.toml: write every licence exception as a [[licenses.exceptions]] table with a "
                  "'# reason:' comment above it (inline exception arrays cannot carry a reason)")
    for i in headers:
        j, comments = i - 1, []
        while j >= 0 and lines[j].strip().startswith("#"):
            comments.append(lines[j])
            j -= 1
        crate = next((l.split("=", 1)[1].strip().strip('"') for l in lines[i + 1:i + 4] if l.strip().startswith("crate")), "?")
        if not any("reason:" in c and REGISTER in c for c in comments):
            rep.error(f"deny.toml: exception for crate '{crate}' has no '# reason:' comment pointing to {REGISTER}")


def load_gate_config(repo: Path, rep: Report) -> dict:
    p = repo / GATE_CONFIG
    cfg = tomllib.loads(p.read_text()) if p.exists() else {}
    for kind in ("uncovered", "npm_exceptions"):
        for e in cfg.get(kind, []):
            if REGISTER not in e.get("reason", ""):
                rep.error(f"{GATE_CONFIG}: {kind} entry {e.get('path') or e.get('package') or e.get('licence')} needs a reason pointing to {REGISTER}")
    return cfg


# ---------------------------------------------------------------- 2. coverage

def cargo_members(repo: Path, lock: str) -> set[str]:
    """Manifests covered by this lockfile: every path package in the resolved graph (members and path dependencies)."""
    manifest = repo / os.path.dirname(lock) / "Cargo.toml"
    before = (repo / lock).read_bytes()
    try:
        out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--manifest-path", str(manifest)],
                             check=True, capture_output=True).stdout
    finally:
        if (repo / lock).read_bytes() != before:
            (repo / lock).write_bytes(before)
    meta = json.loads(out)
    members = {os.path.relpath(p["manifest_path"], repo) for p in meta["packages"] if p.get("source") is None}
    members.add(os.path.relpath(manifest, repo))
    return members


def npm_members(repo: Path, lock: str) -> set[str]:
    data = json.loads((repo / lock).read_text())
    base = os.path.dirname(lock)
    return {os.path.normpath(os.path.join(base, k, "package.json")) for k in data.get("packages", {}) if "node_modules/" not in k and not k.startswith("node_modules")}


def check_coverage(repo: Path, cfg: dict, cargo_locks: list[str], npm_locks: list[str], rep: Report, skip_cargo: bool) -> None:
    uncovered = {e["path"] for e in cfg.get("uncovered", [])}
    covered: set[str] = set()
    if not skip_cargo:
        for lock in cargo_locks:
            covered |= cargo_members(repo, lock)
    for lock in npm_locks:
        covered |= npm_members(repo, lock)
    kinds = (set() if skip_cargo else {"Cargo.toml"}) | {"package.json"}
    for m in tracked(repo, kinds):
        if m in covered:
            if m in uncovered:
                rep.warn(f"{m} is listed under [[uncovered]] in {GATE_CONFIG} but is now covered by a lockfile: remove the entry")
            continue
        if m not in uncovered:
            rep.error(f"{m}: not covered by any lockfile, so its dependencies are not checked. Commit a lockfile, or list it "
                      f"under [[uncovered]] in {GATE_CONFIG} with a reason pointing to {REGISTER}")


# ---------------------------------------------------------------- 3. Rust

def check_cargo(repo: Path, deny: Path, cargo_locks: list[str], rep: Report) -> None:
    for lock in cargo_locks:
        manifest = repo / os.path.dirname(lock) / "Cargo.toml"
        before = (repo / lock).read_bytes()
        try:
            r = subprocess.run(["cargo", "deny", "--color", "never", "--manifest-path", str(manifest), "--config", str(deny),
                                "check", "licenses"], capture_output=True, text=True)
        finally:
            # A stale lockfile is refreshed in place by cargo; leave the working tree as it was.
            if (repo / lock).read_bytes() != before:
                (repo / lock).write_bytes(before)
        if r.returncode != 0:
            details = []
            for l in r.stderr.splitlines():
                if "┌─" in l and "/Cargo.toml" in l:  # names the crate: .../<crate>-<version>/Cargo.toml
                    details.append("crate " + l.split("/Cargo.toml")[0].rsplit("/", 1)[-1])
                elif "license =" in l or l.startswith("error") or "rejected" in l:
                    details.append(l)
            rep.error(f"{lock}: cargo deny check licenses failed\n      " + "\n      ".join(details[:40] or r.stderr.splitlines()[-20:]))
        else:
            print(f"ok    {lock}: cargo deny check licenses")


# ---------------------------------------------------------------- 4. npm

TOKEN = re.compile(r"\s*(\(|\)|[A-Za-z0-9.+:-]+)")


def spdx_ok(expr: str, allowed: set[str]) -> bool:
    """Evaluate an SPDX expression: OR needs one allowed side, AND needs both, `X WITH Y` must be allowed as a whole."""
    toks = TOKEN.findall(expr)
    if "".join(toks).replace(" ", "") != expr.replace(" ", ""):
        return False
    pos = 0

    def peek() -> str | None:
        return toks[pos] if pos < len(toks) else None

    def take() -> str:
        nonlocal pos
        pos += 1
        return toks[pos - 1]

    def atom() -> bool:
        t = take() if peek() else ""
        if t == "(":
            v = or_expr()
            if take() != ")":
                raise ValueError
            return v
        if t in ("", ")", "AND", "OR", "WITH"):
            raise ValueError
        if peek() == "WITH":
            take()
            return f"{t} WITH {take()}" in allowed
        return t in allowed

    def and_expr() -> bool:
        v = atom()
        while peek() == "AND":
            take()
            v = atom() and v
        return v

    def or_expr() -> bool:
        v = and_expr()
        while peek() == "OR":
            take()
            v = and_expr() or v
        return v

    try:
        v = or_expr()
        return v and pos == len(toks)
    except (ValueError, IndexError):
        return False


def check_npm(repo: Path, allowed: set[str], cfg: dict, npm_locks: list[str], rep: Report) -> None:
    # An exception names a package and its exact licence string, or only a licence (then it covers every package
    # with exactly that licence string; use it for a permissive licence that many packages share).
    exceptions = {(e.get("package", "*"), e["licence"]) for e in cfg.get("npm_exceptions", [])}
    used: set[tuple[str, str]] = set()
    for lock in npm_locks:
        data = json.loads((repo / lock).read_text())
        if data.get("lockfileVersion", 1) < 2:
            rep.error(f"{lock}: lockfileVersion < 2 records no licences; regenerate it with npm 7 or later")
            continue
        bad = 0
        for key, pkg in sorted(data.get("packages", {}).items()):
            if "node_modules/" not in key and not key.startswith("node_modules"):
                continue  # the project itself or one of its workspaces: first-party
            if pkg.get("link"):
                continue  # symlink to a workspace: first-party
            name = key.rsplit("node_modules/", 1)[-1]
            lic = pkg.get("license")
            if not isinstance(lic, str) or not lic.strip():
                lic = "<none>"
            if lic != "<none>" and spdx_ok(lic, allowed):
                continue
            hit = next((k for k in ((name, lic), ("*", lic)) if k in exceptions), None)
            if hit:
                used.add(hit)
                continue
            bad += 1
            dev = " (dev)" if pkg.get("dev") else ""
            rep.error(f"{lock}: {name}@{pkg.get('version')}{dev} has licence {lic}, not in the allow-list and no exception")
        if not bad:
            print(f"ok    {lock}: {sum(1 for k in data.get('packages', {}) if 'node_modules' in k)} packages")
    for e in sorted(exceptions - used):
        rep.warn(f"{GATE_CONFIG}: npm exception {e[0]} ({e[1]}) matches no package any more: remove it")


# ---------------------------------------------------------------- 5. API-only services

# Markers are built by concatenation so that this file does not match its own check.
AGPL_TEXT = re.compile(r"GNU AFFERO " + r"GENERAL PUBLIC LICENSE", re.I)
AGPL_SPDX = re.compile(r"SPDX-License-" + r"Identifier:\s*\(?\s*AGPL", re.I)
# A registry or repository path: `host.tld[:port]/seg/seg...` or `git@host.tld:seg/seg`, with an optional scheme.
# Characters of shell variables are kept, so a release URL with `$TAG` stays one token.
PATH_TOKEN = re.compile(r"(?<![\w.$@-])(?:[a-z][\w+.-]*://)?(?:[\w.-]+@)?([\w-]+(?:\.[\w-]+)+)(?::\d+)?[/:]"
                        r"((?:[\w.${}@-]+)(?:/[\w.${}:@-]+)*)", re.I)
SHORTHAND = re.compile(r"(?<![\w.-])(?:github|gitlab|bitbucket):([\w.-]+)/([\w.-]+)", re.I)
# Keys that name a container image in YAML, JSON, TOML, HCL or Helm values.
IMAGE_KEY = re.compile(r"""["']?\b(?:image|images|repository|imageName|image_name|baseImage|base_image)\b["']?\s*[:=]\s*["']?([^\s"',}#\\]+)""", re.I)
CONTAINER_CMD = re.compile(r"\b(?:docker|podman|buildah|nerdctl)\b(?:\s+buildx)?\s+(?:image\s+)?(?:build|tag|commit|import|push|bud)\b", re.I)
RELEASE = re.compile(r"/releases/download/(?:\$\{?\w+\}?|[\w.-]+)/[\w.${}-]+")
ARCHIVE_EXT = (".tar", ".tgz", ".tar.gz", ".gz", ".zip", ".jar", ".whl", ".tar.xz", ".txz", ".tar.bz2", ".tbz2")
UNSCANNABLE_EXT = (".7z", ".zst", ".rar", ".deb", ".rpm", ".apk", ".xz", ".bz2", ".lz4")
SCAN_LIMIT = 256 * 1024 * 1024  # bytes of archive members read before giving up (then the archive fails)


def image_repo(ref: str) -> str:
    """`registry/path/name:tag@digest` -> `registry/path/name` (lower case)."""
    ref = ref.split("@", 1)[0]
    slash = ref.rfind("/")
    colon = ref.rfind(":")
    return (ref[:colon] if colon > slash else ref).lower()


def is_dockerfile(path: str) -> bool:
    b = os.path.basename(path)
    return b.startswith(("Dockerfile", "Containerfile")) or b.endswith((".Dockerfile", ".dockerfile", ".Containerfile"))


def glob_re(g: str) -> re.Pattern:
    """`**/` spans directories, `*` and `?` stay inside one path segment (fnmatch's `*` crosses `/`)."""
    out, i = "", 0
    while i < len(g):
        if g.startswith("**/", i):
            out, i = out + "(?:[^/]+/)*", i + 3
        elif g[i] == "*":
            out, i = out + "[^/]*", i + 1
        elif g[i] == "?":
            out, i = out + "[^/]", i + 1
        else:
            out, i = out + re.escape(g[i]), i + 1
    return re.compile(out + r"\Z")


def check_exempt(exempt: list, files: set[str], rep: Report) -> list[re.Pattern]:
    """Only documents under docs/ may be exempted by a glob; anything else is named one file at a time."""
    pats = []
    for g in exempt:
        if any(c in g for c in "*?["):
            if not (g.startswith("docs/") and g.endswith(".md")):
                rep.error(f"{GATE_CONFIG}: api_only_exempt entry '{g}' is too wide: a glob must start with docs/ and end "
                          f"with .md; name any other file exactly")
                continue
        elif g not in files:
            rep.warn(f"{GATE_CONFIG}: api_only_exempt entry '{g}' is not a tracked file: remove it")
        pats.append(glob_re(g))
    return pats


def archive_members(path: Path):
    """Yield (member name, first bytes) of a tar, zip or gzip file. Raises on a format it cannot read."""
    import gzip, tarfile, zipfile
    budget = SCAN_LIMIT
    if zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as z:
            for i in z.infolist():
                data = z.open(i).read(min(i.file_size, budget)) if not i.is_dir() else b""
                budget -= len(data)
                yield i.filename, data
                if budget <= 0:
                    raise ValueError("archive larger than the scan limit")
        return
    try:
        with tarfile.open(path, "r:*") as t:
            for m in t:
                f = t.extractfile(m) if m.isfile() else None
                data = f.read(min(m.size, budget)) if f else b""
                budget -= len(data)
                yield m.name, data
                if budget <= 0:
                    raise ValueError("archive larger than the scan limit")
        return
    except tarfile.ReadError:
        pass
    with gzip.open(path) as g:
        yield path.name[:-3], g.read(budget)


class Scan:
    def __init__(self, services: list[dict], rep: Report) -> None:
        self.services, self.rep, self.bad = services, rep, 0
        self.tokens = [(s, [t.lower() for t in s.get("image_names", [])]) for s in services]

    def fail(self, msg: str) -> None:
        self.bad += 1
        self.rep.error(msg)

    def service_of(self, name: str) -> dict | None:
        n = name.lower()
        return next((s for s, toks in self.tokens if any(t in n for t in toks)), None)

    def official(self, s: dict, ref: str) -> bool:
        r = image_repo(re.sub(r"^[a-z][\w+.-]*://", "", ref, flags=re.I))
        return r in [i.lower() for i in s.get("images", [])]

    def release_download(self, s: dict, host: str, path: str) -> bool:
        """`host/owner/name/releases/download/<tag>/<asset>` of the service's own source repository, nothing more."""
        if not s.get("release_downloads"):
            return False
        segs = path.split("/")
        repo = f"{host}/{segs[0]}/{segs[1] if len(segs) > 1 else ''}".lower()
        rest = "/" + "/".join(segs[2:])
        return (repo in [r.lower() for r in s.get("source", [])] and ".." not in segs
                and RELEASE.fullmatch(rest) is not None)

    def text(self, f: str, text: str, adr_of=lambda s: s["adr"]) -> None:
        if AGPL_TEXT.search(text) or AGPL_SPDX.search(text):
            self.fail(f"{f}: AGPL licence text or SPDX header in the tree: AGPL code is never vendored or copied into this "
                      f"repository; run the service as its official image (see {REGISTER}#rules, rule 3)")
        if not any(t in text.lower() for _, toks in self.tokens for t in toks):
            return
        lines = text.splitlines()
        for n, l in enumerate(lines, 1):
            # 1. A repository or registry path whose name (the segment after the owner) names the service.
            for m in PATH_TOKEN.finditer(l):
                host, path = m.group(1), m.group(2).rstrip(".:")
                segs = path.split("/")
                if len(segs) < 2:
                    continue
                name = re.sub(r"(\.git)?([:@].*)?$", "", segs[1], flags=re.I)
                s = self.service_of(name)
                if not s or "." in name or name.lower() in [r.lower() for r in s.get("allowed_repos", [])]:
                    continue
                if self.official(s, f"{host}/{segs[0]}/{segs[1]}") and len(segs) == 2:
                    continue  # the official image, any tag or digest
                if self.release_download(s, host, path):
                    continue
                self.fail(f"{f}:{n}: {m.group(0)} names a {s['service']} repository or image that is neither an official "
                          f"image ({', '.join(s.get('images', []))}) nor an official release download: a fork, source "
                          f"dependency, submodule, source archive or self-built image. {s['service']} is used through "
                          f"its API only ({adr_of(s)})")
            for m in SHORTHAND.finditer(l):
                s = self.service_of(m.group(2))
                if s:
                    self.fail(f"{f}:{n}: {m.group(0)} is a source dependency on a {s['service']} repository: "
                              f"{s['service']} is used through its API only ({adr_of(s)})")
            # 2. An image named by key (compose, Helm, JSON, Kubernetes) that is not official.
            for m in IMAGE_KEY.finditer(l):
                ref = m.group(1)
                s = self.service_of(ref)
                if s and not self.official(s, ref):
                    self.fail(f"{f}:{n}: image {ref} is not an official {s['service']} image "
                              f"({', '.join(s.get('images', []))}): a self-built or forked image ({adr_of(s)})")
            # 3. Building, tagging or pushing an image that names the service.
            if CONTAINER_CMD.search(l):
                s = self.service_of(l)
                if s:
                    self.fail(f"{f}:{n}: builds, tags or pushes a {s['service']} image: a self-built image is a modified "
                              f"version. Run the official image unchanged ({adr_of(s)})")

    def dockerfile(self, f: str, text: str) -> None:
        args: dict[str, str] = {}
        stages: set[str] = set()
        mentions = self.service_of(text)
        for n, raw in enumerate(text.splitlines(), 1):
            l = raw.strip()
            m = re.match(r"ARG\s+(\w+)(?:=(\S*))?", l, re.I)
            if m:
                args[m.group(1)] = m.group(2).strip("\"'") if m.group(2) else ""
                continue
            refs = []
            m = re.match(r"FROM\s+(?:--\S+\s+)*(\S+)(?:\s+AS\s+(\S+))?", l, re.I)
            if m:
                refs.append(m.group(1))
                if m.group(2):
                    stages.add(m.group(2).lower())
            refs += re.findall(r"(?:--from=|\bfrom=)([^\s,]+)", l, re.I)
            for ref in refs:
                resolved = re.sub(r"\$\{?(\w+)\}?", lambda v: args.get(v.group(1)) or v.group(0), ref)
                if resolved.lower() in stages or resolved.lower() == "scratch":
                    continue
                if "$" in resolved:
                    if mentions:
                        self.fail(f"{f}:{n}: image {ref} cannot be resolved from the file and the file names "
                                  f"{mentions['service']}: give the base image literally ({mentions['adr']})")
                    continue
                s = self.service_of(image_repo(resolved).rsplit("/", 1)[-1])
                if s:
                    self.fail(f"{f}:{n}: builds on {resolved}: a derived {s['service']} image is a modified version. "
                              f"Run the official image unchanged; configure it with environment, mounted config "
                              f"files and its API ({s['adr']})")

    def binary(self, f: str, data: bytes) -> None:
        low = data.lower()
        s = next((s for s, toks in self.tokens if any(t.encode() in low for t in toks)), None)
        if s:
            self.fail(f"{f}: binary file containing '{s['image_names'][0]}': a committed {s['service']} build or copy "
                      f"is a vendored copy ({s['adr']})")
        if AGPL_TEXT.search(data.decode("latin-1")):
            self.fail(f"{f}: binary file containing AGPL licence text: a vendored AGPL build ({REGISTER}#rules, rule 3)")

    def archive(self, f: str, path: Path) -> None:
        try:
            for name, data in archive_members(path):
                s = self.service_of(name)
                if s:
                    self.fail(f"{f}: archive member {name} names {s['service']}: a vendored copy ({s['adr']})")
                if b"\0" in data[:8192]:
                    self.binary(f"{f}!{name}", data)
                else:
                    self.text(f"{f}!{name}", data.decode("utf-8", "replace"))
        except Exception as e:  # noqa: BLE001 - any unreadable archive is refused, not skipped
            self.fail(f"{f}: archive cannot be scanned ({e}): commit no archives, or keep them out of the tree")


def check_api_only(repo: Path, cfg: dict, rep: Report) -> None:
    services = cfg.get("api_only", [])
    if not services:
        rep.error(f"{GATE_CONFIG}: no [[api_only]] entry: the AGPL identity server's rule (ADR 006) would go unchecked")
    for s in services:
        for key in ("service", "adr", "source", "images", "image_names", "reason"):
            if not s.get(key):
                rep.error(f"{GATE_CONFIG}: api_only entry {s.get('service', '?')} needs '{key}'")
        if REGISTER not in s.get("reason", "") or s.get("adr", "") not in s.get("reason", ""):
            rep.error(f"{GATE_CONFIG}: api_only entry {s.get('service', '?')} needs a reason pointing to {REGISTER} and its ADR")
    out = subprocess.run(["git", "-C", str(repo), "ls-files", "-z"], check=True, capture_output=True).stdout
    files = sorted(f for f in out.decode().split("\0") if f)
    exempt = check_exempt(cfg.get("api_only_exempt", []), set(files), rep)
    scan = Scan(services, rep)
    for f in files:
        if any(p.match(f) for p in exempt):
            continue
        p = repo / f
        if not p.is_file():
            continue  # submodule entry or deleted file; .gitmodules itself is scanned as text
        if f.lower().endswith(UNSCANNABLE_EXT):
            scan.fail(f"{f}: archive format the gate cannot read: commit no archives, or keep them out of the tree")
            continue
        if f.lower().endswith(ARCHIVE_EXT):
            scan.archive(f, p)
            continue
        data = p.read_bytes()
        if b"\0" in data[:8192]:
            scan.binary(f, data)
            continue
        text = data.decode("utf-8", "replace")
        scan.text(f, text)
        if is_dockerfile(f):
            scan.dockerfile(f, text)
    if not scan.bad and services:
        print(f"ok    api-only services ({', '.join(s['service'] for s in services)}): {len(files)} tracked files")


# ---------------------------------------------------------------- 6. GitHub Actions

USES = re.compile(r"^\s*(?:-\s+)?uses:\s*[\"']?([^\s\"'#]+)", re.M)


def action_repo(ref: str) -> str:
    """owner/repo of a `uses:` value (owner/repo[/path]@ref, docker://image)."""
    if ref.startswith("docker://"):
        return ref
    return "/".join(ref.split("@", 1)[0].split("/")[:2])


def check_actions(repo: Path, cfg: dict, allowed: set[str], rep: Report) -> None:
    listed: dict[str, dict] = {}
    for e in cfg.get("actions", []):
        name = e.get("repo", "?")
        if REGISTER not in e.get("reason", ""):
            rep.error(f"{GATE_CONFIG}: actions entry {name} needs a reason pointing to {REGISTER}")
        if e.get("own") is not True and not spdx_ok(e.get("licence", ""), allowed):
            rep.error(f"{GATE_CONFIG}: action {name} has licence {e.get('licence') or '<none>'}, outside the allow-list")
        listed[name] = e
    out = subprocess.run(["git", "-C", str(repo), "ls-files", "-z", ".github"], check=True, capture_output=True).stdout
    files = [f for f in out.decode().split("\0") if re.fullmatch(r"\.github/(workflows/[^/]+|actions/.+/action)\.ya?ml", f)]
    used: dict[str, str] = {}
    for f in files:
        for ref in USES.findall((repo / f).read_text(encoding="utf-8")):
            if not ref.startswith("./"):
                used.setdefault(action_repo(ref), f)
    for name, f in sorted(used.items()):
        if name not in listed:
            rep.error(f"{f}: action {name} is not listed under [[actions]] in {GATE_CONFIG} (licence unchecked)")
    for name in sorted(set(listed) - set(used)):
        rep.warn(f"{GATE_CONFIG}: actions entry {name} is not used by any workflow: remove it")
    if not rep.errors:
        print(f"ok    actions: {len(used)} used, all listed with an allowed licence")


# ---------------------------------------------------------------- main

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", default=None)
    ap.add_argument("--skip-cargo", action="store_true")
    ap.add_argument("--skip-npm", action="store_true")
    ap.add_argument("--skip-api-only", action="store_true", help="skip check 5 (the self-test's dependency fixtures)")
    ap.add_argument("--api-only", action="store_true", help="run only checks 5 and 6 (fast, no cargo; CI runs it on every change)")
    a = ap.parse_args()
    repo = Path(a.repo or subprocess.run(["git", "rev-parse", "--show-toplevel"], check=True, capture_output=True,
                                         text=True).stdout.strip()).resolve()
    rep = Report()
    if a.api_only:
        cfg = load_gate_config(repo, rep)
        check_api_only(repo, cfg, rep)
        check_actions(repo, cfg, set(tomllib.loads((repo / "deny.toml").read_text())["licenses"]["allow"]), rep)
        print(f"\napi-only check: {len(rep.errors)} failure(s)")
        return 1 if rep.errors else 0
    deny = repo / "deny.toml"
    allowed = set(tomllib.loads(deny.read_text())["licenses"]["allow"])
    check_deny_reasons(deny, rep)
    cfg = load_gate_config(repo, rep)
    cargo_locks = tracked(repo, {"Cargo.lock"})
    npm_locks = tracked(repo, {"package-lock.json"})
    check_coverage(repo, cfg, cargo_locks, npm_locks, rep, a.skip_cargo)
    if not a.skip_cargo:
        check_cargo(repo, deny, cargo_locks, rep)
    if not a.skip_npm:
        check_npm(repo, allowed, cfg, npm_locks, rep)
    if not a.skip_api_only:
        check_api_only(repo, cfg, rep)
    check_actions(repo, cfg, allowed, rep)
    print(f"\nlicence gate: {len(rep.errors)} failure(s), {len(rep.warnings)} warning(s)")
    return 1 if rep.errors else 0


if __name__ == "__main__":
    sys.exit(main())
