#!/usr/bin/env python3
"""Mutation check for the licence gate (AGENTS rule 4: a check must be shown failing on a broken input).

Builds small throw-away repositories that use the real deny.toml, then runs gate.py on each:
the clean fixture must pass, and every broken fixture (GPL dev-dependency, AGPL/BUSL/unknown npm licence,
exception without a reason, project without a lockfile) must fail. Offline: Rust fixtures use path crates only.
The api-only cases (check 5, ADR 006) use the real gate.toml, so dropping or weakening its [[api_only]] entry
makes a planted case pass and the self-test fail.

Usage: tools/licences/selftest.py [--skip-cargo] [--api-only]
"""
from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
GATE = HERE / "gate.py"


def write(root: Path, rel: str, text: str) -> None:
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)


def cargo_fixture(root: Path, dep_licence: str) -> None:
    # vendor/ is excluded so the third-party crate is a real dependency, not an implicit workspace member
    # (members are checked on other paths and would hide a dev-dependency blind spot).
    write(root, "Cargo.toml", '[workspace]\nresolver = "2"\nmembers = ["app"]\nexclude = ["vendor"]\n')
    write(root, "app/Cargo.toml", '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\npublish = false\n'
          'license = "UNLICENSED"\n\n[dev-dependencies]\nthird-party = { path = "../vendor/third-party" }\n')
    write(root, "app/src/lib.rs", "")
    write(root, "vendor/third-party/Cargo.toml", '[package]\nname = "third-party"\nversion = "1.0.0"\nedition = "2021"\n'
          f'license = "{dep_licence}"\n')
    write(root, "vendor/third-party/src/lib.rs", "")
    subprocess.run(["cargo", "generate-lockfile", "--offline", "--manifest-path", str(root / "Cargo.toml")],
                   check=True, capture_output=True)


def npm_fixture(root: Path, packages: dict[str, str | None], dev: bool = False) -> None:
    pk: dict = {"": {"name": "fixture", "version": "1.0.0"}}
    for name, lic in packages.items():
        e: dict = {"version": "1.0.0", "resolved": f"https://registry.npmjs.org/{name}/-/{name}-1.0.0.tgz"}
        if lic is not None:
            e["license"] = lic
        if dev:
            e["dev"] = True
        pk[f"node_modules/{name}"] = e
    write(root, "web/package.json", json.dumps({"name": "fixture", "version": "1.0.0"}))
    write(root, "web/package-lock.json", json.dumps({"name": "fixture", "lockfileVersion": 3, "packages": pk}))


def run_case(name: str, needle: str | None, build, cargo: bool, api_only: bool = False) -> bool:
    """needle None: the gate must pass. Otherwise it must fail AND its output must contain needle (the right reason)."""
    expect_fail = needle is not None
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        shutil.copy(REPO / "deny.toml", root / "deny.toml")
        build(root)
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        subprocess.run(["git", "-C", str(root), "add", "-A"], check=True)
        # Check 5 has its own cases (api_only_cases) with the real gate.toml; these fixtures carry none.
        args = [sys.executable, str(GATE), "--repo", str(root), "--skip-api-only"] + ([] if cargo else ["--skip-cargo"])
        if api_only:
            args = [sys.executable, str(GATE), "--repo", str(root), "--api-only"]
        r = subprocess.run(args, capture_output=True, text=True)
        failed = r.returncode != 0
        ok = failed == expect_fail and (needle is None or needle in r.stdout)
        print(f"{'ok  ' if ok else 'BAD '} {name}: gate {'failed' if failed else 'passed'} (expected {'fail' if expect_fail else 'pass'})")
        if not ok:
            print("     " + r.stdout.replace("\n", "\n     "))
        return ok


# The markers are built by concatenation so that this tracked file does not trip the check it tests.
UPSTREAM = "github.com/" + "zitadel/zitadel"
AGPL_LICENCE = "GNU AFFERO " + "GENERAL PUBLIC LICENSE\nVersion 3, 19 November 2007\n"
OFFICIAL = "ghcr.io/zitadel/zitadel:v4.20.6"
OFFICIAL_REPO = OFFICIAL.split(":")[0]


def api_only_cases() -> list:
    real = (REPO / "tools/licences/gate.toml").read_text()

    def case(*files: tuple[str, str], config: str | None = None):
        def build(root: Path) -> None:
            write(root, "tools/licences/gate.toml", real if config is None else config)
            for rel, text in files:
                if isinstance(text, bytes):
                    (root / rel).parent.mkdir(parents=True, exist_ok=True)
                    (root / rel).write_bytes(text)
                else:
                    write(root, rel, text)
        return build

    def tgz(members: dict[str, bytes]) -> bytes:
        import io, tarfile
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as t:
            for name, data in members.items():
                info = tarfile.TarInfo(name)
                info.size = len(data)
                t.addfile(info, io.BytesIO(data))
        return buf.getvalue()

    compose = "services:\n  idp:\n    image: {}\n    command: start-from-init\n"
    owner, name = UPSTREAM.split("/")[1:]
    fork = f"github.com/acme/{name}"
    named = "names a Zitadel repository or image"
    release = f"https://{UPSTREAM}/releases/download"
    return [
        ("api-only clean: official image and release binary, API URLs, a doc naming upstream", None, case(
            ("ops/compose.yaml", compose.format(OFFICIAL)),
            ("ops/values.yaml", f"image:\n  repository: {OFFICIAL_REPO}\n  tag: v4.20.6\n"),
            ("docs/identity.md", f"Upstream: https://{UPSTREAM}\n"),
            ("scripts/run.sh", f'curl -sSfL "{release}/$ZVER/zitadel-linux-amd64.tar.gz"\n'
                               f'curl -sSfL "{release}/v4.20.6/checksums.txt"\n'
                               f"docker run --rm {OFFICIAL} --version\n"
                               'curl "https://id.example.test/oauth/v2/token" -H "x-zitadel-orgid: 1"\n'),
            ("web/package-lock.json", '{"packages": {"node_modules/@zitadel/client": {"resolved": '
                                      '"https://registry.npmjs.org/@zitadel/client/-/client-1.0.0.tgz"}}}\n'),
            ("ops/Dockerfile", "ARG BASE=node:24-alpine\nFROM $BASE AS build\nFROM build\nCOPY --from=build /a /b\n"))),
        ("api-only separate SDK repository listed under allowed_repos", None, case(
            ("svc/main.go", f'package main\n\nimport _ "{UPSTREAM}-go/v3/pkg/client"\n'),
            config=real.replace("image_names = [", f'allowed_repos = ["{name}-go"]\nimage_names = [', 1))),
        ("api-only separate SDK repository not listed", named, case(
            ("svc/main.go", f'package main\n\nimport _ "{UPSTREAM}-go/v3/pkg/client"\n'))),
        # Finding 1: forks and source dependencies, under the upstream owner or any other.
        ("api-only vendored copy (upstream go.mod)", named, case(
            ("third_party/idp/go.mod", f"module {UPSTREAM}\n\ngo 1.24\n"))),
        ("api-only linked code (Go import of the server)", named, case(
            ("svc/main.go", f'package main\n\nimport _ "{UPSTREAM}/internal/api"\n'))),
        ("api-only fork as a git submodule", named, case(
            (".gitmodules", f'[submodule "idp"]\n\tpath = third_party/idp\n\turl = https://{UPSTREAM}.git\n'))),
        ("api-only fork as an scp-style remote in a script", named, case(
            ("scripts/fetch.sh", f"git clone git@{UPSTREAM.replace('/', ':', 1)}.git build/idp\n"))),
        ("api-only cargo git dependency", named, case(
            ("crates/x/Cargo.toml", f'[package]\nname = "x"\n[dependencies]\nidp = {{ git = "https://{UPSTREAM}" }}\n'))),
        ("api-only cargo git dependency on a fork under another owner", named, case(
            ("crates/x/Cargo.toml", f'[package]\nname = "x"\n[dependencies]\nidp = {{ git = "https://{fork}" }}\n'))),
        ("api-only npm github: dependency", "is a source dependency on a Zitadel repository", case(
            ("web/package.json", '{"dependencies": {"idp": "github:' + f"{owner}/{name}" + '#v4.20.6"}}'))),
        ("api-only npm github: dependency on a fork under another owner", "is a source dependency on a Zitadel repository", case(
            ("web/package.json", '{"dependencies": {"idp": "github:acme/' + name + '#patch"}}'))),
        # Finding 2: derived and self-built images wherever they are named.
        ("api-only derived image (Dockerfile FROM the official image)", "builds on ghcr.io/zitadel/zitadel", case(
            ("ops/idp/Dockerfile", f"FROM {OFFICIAL}\nCOPY patched-binary /app/server\n"))),
        ("api-only derived image through an ARG default", "builds on ghcr.io/zitadel/zitadel", case(
            ("ops/idp/Dockerfile", f"ARG BASE={OFFICIAL}\nFROM $BASE\n"))),
        ("api-only unresolvable FROM in a file naming the service", "cannot be resolved from the file", case(
            ("ops/idp/Dockerfile", "# Zitadel with our patch\nARG BASE\nFROM ${BASE}\n"))),
        ("api-only COPY --from the official image", "builds on ghcr.io/zitadel/zitadel", case(
            ("ops/app/Dockerfile", f"FROM debian:trixie-slim\nCOPY --from={OFFICIAL} /app/zitadel /usr/bin/\n"))),
        ("api-only self-built image in compose", "image ap-zitadel:patched is not an official Zitadel image", case(
            ("ops/compose.yaml", compose.format("ap-zitadel:patched")))),
        ("api-only forked image in Helm values", named, case(
            ("ops/values.yaml", f"image:\n  repository: ghcr.io/acme/{name}\n  tag: patched\n"))),
        ("api-only forked image in JSON", named, case(
            ("ops/task.json", '{"containerDefinitions": [{"image":"ghcr.io/acme/' + name + ':p"}]}\n'))),
        ("api-only image built by a shell command", "builds, tags or pushes a Zitadel image", case(
            ("scripts/build.sh", f"docker build -t reg/{name}:p ./idp-src\n"))),
        # Finding 3: vendored copies hidden behind a document name, in a binary or in an archive.
        ("api-only AGPL licence text vendored", "AGPL licence text or SPDX header", case(
            ("third_party/idp/LICENSE", AGPL_LICENCE))),
        ("api-only AGPL licence text in a .md outside docs/", "AGPL licence text or SPDX header", case(
            ("v/LICENSE.md", AGPL_LICENCE), ("v/a.go", "package a\n"))),
        ("api-only AGPL SPDX header in a source file", "AGPL licence text or SPDX header", case(
            ("crates/x/src/lib.rs", "// SPDX-License-" + "Identifier: AGPL-3.0-only\n"))),
        ("api-only committed binary of the service", "binary file containing 'zitadel'", case(
            ("bin/idp", b"\x7fELF\x00\x00" + b"github.com/" + b"zitadel/zitadel/cmd\x00"))),
        ("api-only committed archive with the source", "archive member", case(
            ("vendor/idp.tgz", tgz({"zitadel-4.20.6/go.mod": f"module {UPSTREAM}\n".encode()})))),
        ("api-only archive format the gate cannot read", "archive format the gate cannot read", case(
            ("vendor/idp.7z", b"7z\xbc\xaf\x27\x1c\x00\x04"))),
        # Finding 4: the release-download allowance is exact.
        ("api-only source archive download (not a release artefact)", named, case(
            ("scripts/run.sh", f'curl -sSfL "https://{UPSTREAM}/archive/refs/tags/$V.tar.gz"\n'))),
        ("api-only release path with traversal", named, case(
            ("scripts/run.sh", f'curl -sSfL "{release}/v1/../../archive/v1.tgz"\n'))),
        ("api-only release path with a segment after the asset", named, case(
            ("scripts/run.sh", f'curl -sSfL "{release}/v1/assets/source.tgz"\n'))),
        ("api-only release path that climbs out with ..", named, case(
            ("scripts/run.sh", f'curl -sSfL "{release}/../v1.tgz"\n'))),
        ("api-only release download when the config does not allow one", named, case(
            ("scripts/run.sh", f'curl -sSfL "{release}/v1/server.tar.gz"\n'),
            config=real.replace("release_downloads = true", "release_downloads = false"))),
        ("api-only image under the official repository path", named, case(
            ("scripts/run.sh", f"docker run {OFFICIAL_REPO}/patched:v1\n"))),
        # Finding 5: the configuration itself cannot be emptied or widened.
        ("api-only config without [[api_only]]", "no [[api_only]] entry", case(
            ("svc/main.go", "package main\n"), config=real.split("[[api_only]]")[0])),
        ("api-only exemption widened to every file", "api_only_exempt entry '*' is too wide", case(
            ("third_party/idp/go.mod", f"module {UPSTREAM}\n"),
            config=re.sub(r"api_only_exempt = \[.*?\]", 'api_only_exempt = ["*"]', real, flags=re.S))),
        ("api-only exemption glob: * stays inside one directory", "AGPL licence text or SPDX header", case(
            ("docs/vendor/idp/LICENSE.md", AGPL_LICENCE),
            config=re.sub(r"api_only_exempt = \[.*?\]", 'api_only_exempt = ["docs/*.md", "tools/licences/gate.toml"]', real, flags=re.S))),
        ("api-only exemption glob outside docs/", "api_only_exempt entry '**/*.md' is too wide", case(
            ("v/LICENSE.md", AGPL_LICENCE),
            config=re.sub(r"api_only_exempt = \[.*?\]", 'api_only_exempt = ["**/*.md"]', real, flags=re.S))),
        # Check 6: GitHub Actions.
        ("workflow with listed MIT actions and a local action", None, case(
            (".github/workflows/w.yml", "jobs:\n  j:\n    steps:\n      - uses: actions/checkout@v4\n"
             "      - uses: ./.github/actions/local\n      - uses: actions/cache/restore@0057852bfaa89a56745cba8c7296529d2fc39830\n"))),
        ("workflow using an unlisted action", "action some-owner/unknown-action is not listed under [[actions]]", case(
            (".github/workflows/w.yml", "jobs:\n  j:\n    steps:\n      - name: x\n        uses: some-owner/unknown-action@v1\n"))),
        ("composite action using an unlisted action", "action some-owner/inner is not listed", case(
            (".github/actions/a/action.yml", "runs:\n  using: composite\n  steps:\n    - uses: 'some-owner/inner@main'\n"))),
        ("reusable workflow call to an unlisted repository", "action other-org/ci is not listed", case(
            (".github/workflows/w.yml", "jobs:\n  j:\n    uses: other-org/ci/.github/workflows/x.yml@main\n"))),
        ("listed action with a copyleft licence (LGPL-3.0)", "action copyleft/cache has licence LGPL-3.0-only", case(
            (".github/workflows/w.yml", "jobs:\n  j:\n    steps:\n      - uses: copyleft/cache@v2\n"),
            config=real + '\n[[actions]]\nrepo = "copyleft/cache"\nlicence = "LGPL-3.0-only"\nreason = "fixture; see docs/licences.md#github-actions"\n')),
        ("actions entry without a reason", "actions entry plain/act needs a reason pointing to docs/licences.md", case(
            (".github/workflows/w.yml", "jobs:\n  j:\n    steps:\n      - uses: plain/act@v1\n"),
            config=real + '\n[[actions]]\nrepo = "plain/act"\nlicence = "MIT"\nreason = "fine"\n')),
    ]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-cargo", action="store_true")
    ap.add_argument("--api-only", action="store_true", help="run only the api-only cases (fast, no cargo)")
    a = ap.parse_args()
    cargo = not a.skip_cargo
    api = [run_case(n, e, b, cargo, api_only=True) for n, e, b in api_only_cases()]
    if a.api_only:
        print(f"\nselftest (api-only): {api.count(True)}/{len(api)} as expected")
        return 0 if all(api) else 1

    def with_gate_toml(text: str):
        return lambda root: write(root, "tools/licences/gate.toml", text)

    def both(*fns):
        return lambda root: [f(root) for f in fns]

    reason_ok = 'reason = "fixture; see docs/licences.md#npm-exceptions"'
    cases = [
        ("clean npm (MIT, ISC, 'MIT OR GPL-3.0')", None, lambda r: npm_fixture(r, {"a": "MIT", "b": "ISC", "c": "(MIT OR GPL-3.0)"})),
        ("npm GPL-3.0 package", "gpl-pkg@1.0.0 has licence GPL-3.0-only", lambda r: npm_fixture(r, {"a": "MIT", "gpl-pkg": "GPL-3.0-only"})),
        ("npm AGPL-3.0 dev package", "agpl-pkg@1.0.0 (dev) has licence AGPL-3.0-or-later", lambda r: npm_fixture(r, {"agpl-pkg": "AGPL-3.0-or-later"}, dev=True)),
        ("npm BUSL-1.1 package", "has licence BUSL-1.1", lambda r: npm_fixture(r, {"bsl-pkg": "BUSL-1.1"})),
        ("npm SSPL-1.0 package", "has licence SSPL-1.0", lambda r: npm_fixture(r, {"sspl-pkg": "SSPL-1.0"})),
        ("npm 'MIT AND GPL-2.0'", "has licence MIT AND GPL-2.0", lambda r: npm_fixture(r, {"mixed": "MIT AND GPL-2.0"})),
        ("npm package without licence", "has licence <none>", lambda r: npm_fixture(r, {"unknown": None})),
        ("npm 'SEE LICENSE IN LICENSE'", "has licence SEE LICENSE IN LICENSE", lambda r: npm_fixture(r, {"custom": "SEE LICENSE IN LICENSE"})),
        ("npm GPL package with an exception and a reason", None, both(
            lambda r: npm_fixture(r, {"gpl-pkg": "GPL-3.0-only"}),
            with_gate_toml(f'[[npm_exceptions]]\npackage = "gpl-pkg"\nlicence = "GPL-3.0-only"\n{reason_ok}\n'))),
        ("npm licence-wide exception covers only that exact licence", "other-pkg@1.0.0 has licence GPL-2.0-only", both(
            lambda r: npm_fixture(r, {"blue": "BlueOak-1.0.0", "other-pkg": "GPL-2.0-only"}),
            with_gate_toml(f'[[npm_exceptions]]\nlicence = "BlueOak-1.0.0"\n{reason_ok}\n'))),
        ("npm exception whose reason does not point to the register", "needs a reason pointing to docs/licences.md", both(
            lambda r: npm_fixture(r, {"gpl-pkg": "GPL-3.0-only"}),
            with_gate_toml('[[npm_exceptions]]\npackage = "gpl-pkg"\nlicence = "GPL-3.0-only"\nreason = "fine"\n'))),
        ("package.json without a lockfile", "other/package.json: not covered by any lockfile", lambda r: write(r, "other/package.json", "{}")),
    ]
    if cargo:
        def deny_exception(comment: str):
            def f(root: Path) -> None:
                p = root / "deny.toml"
                p.write_text(p.read_text() + f'\n{comment}[[licenses.exceptions]]\ncrate = "third-party"\nallow = ["GPL-3.0-only"]\n')
            return f
        cases += [
            ("clean cargo (MIT dev-dependency)", None, lambda r: cargo_fixture(r, "MIT")),
            ("cargo GPL-3.0 dev-dependency", 'license = "GPL-3.0-only"', lambda r: cargo_fixture(r, "GPL-3.0-only")),
            ("cargo BUSL-1.1 dependency", 'license = "BUSL-1.1"', lambda r: cargo_fixture(r, "BUSL-1.1")),
            ("cargo GPL dev-dependency with a reasoned exception", None, both(
                lambda r: cargo_fixture(r, "GPL-3.0-only"),
                deny_exception("# reason: fixture, see docs/licences.md#rust\n"))),
            ("cargo exception without a reason comment", "exception for crate 'third-party' has no '# reason:' comment", both(
                lambda r: cargo_fixture(r, "GPL-3.0-only"), deny_exception(""))),
            ("Cargo.toml without a lockfile", "loose/Cargo.toml: not covered by any lockfile", both(
                lambda r: cargo_fixture(r, "MIT"),
                lambda r: write(r, "loose/Cargo.toml", '[package]\nname = "loose"\nversion = "0.1.0"\n[workspace]\n'))),
        ]
    results = api + [run_case(n, e, b, cargo) for n, e, b in cases]
    print(f"\nselftest: {results.count(True)}/{len(results)} as expected")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
