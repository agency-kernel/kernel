# The demo laptop: two ways to set it up

**Chosen: B (bring a binary).** The owner chose B; [Building the binary for B](#building-the-binary-for-b) says how
to get the bundle. The comparison below is kept for the record. Both run `tools/demo/demo.sh` on a Mac with a local
Postgres and no internet during the demo. They differ in where the server binary is built.

- **A. Build on the laptop:** Homebrew, Postgres and Rust on the laptop; `demo.sh reset` builds the server there.
- **B. Bring a binary:** a release binary built on another Mac (or a macOS CI runner), a local Postgres, and
  `DEMO_BIN=path/to/seeded tools/demo/demo.sh reset`. No Rust on the laptop.

## What was measured, and where

Measured in a cloud Linux container (4 vCPU, x86_64), 29 Nov 2026, on kernel main 5e6c95b. Not a Mac: build times on
an Apple-silicon laptop will differ (likely faster per core, but with fewer or more cores), and Homebrew, Postgres and
Command Line Tools sizes cannot be measured here. Those cells say **to measure** and the commands to do it are below.

| Step | A (build on laptop) | B (bring a binary) |
|---|---|---|
| Rust toolchain (rustup, one stable toolchain) | 624 MB on disk (measured) | not needed |
| Crates downloaded by the first build | 515 MB (measured, `~/.cargo/registry`) | not needed |
| Cold release build of the server's `seeded` example | **260 s** (measured, 4 vCPU); target dir **1.1 GB** | done elsewhere |
| Rebuild after a change to one file | 13 s (measured) | done elsewhere |
| The binary itself | 40 MB in `target/release/examples/` | 40 MB to copy (measured) |
| Postgres server and client | to measure (Homebrew `postgresql@17`) | to measure (Postgres.app or Homebrew) |
| Command Line Tools (git, python3) | to measure; needed for Homebrew and for `python3` | to measure; needed for `python3` (see below) |
| `demo.sh reset` with a built binary (planning cut and reports seeds) | 2 s (measured) | 2 s (measured) |
| First `demo.sh reset` when it also builds (dev profile) | 145 s (measured) | does not apply |
| Network needed for setup | Homebrew, Postgres, rustup, ~515 MB of crates | Postgres, the binary, the repository |
| Network needed during the demo | none (`tools/demo/offline.sh` checks) | none |

## Steps that need the owner's password

From how each installer works on macOS. Each line still needs confirming on the laptop itself: mark it there.

| Step | A | B | Password? |
|---|---|---|---|
| Xcode Command Line Tools (`xcode-select --install`, or the prompt `/usr/bin/python3` shows) | yes | yes, for `python3` and `git` | yes: macOS installs it as an administrator |
| Homebrew (the install script) | yes | only if Postgres comes from Homebrew | yes: `sudo` to create `/opt/homebrew`; the account must be an administrator |
| `brew install postgresql@17` and `brew services start postgresql@17` | yes | if Homebrew | no |
| Postgres.app (download, drag to Applications, start) | no | alternative to Homebrew | only if the account is not an administrator; its command-line tools setup writes `/etc/paths.d`, which asks |
| rustup (`curl https://sh.rustup.rs`) | yes | no | no: installs into the home directory |
| `cargo build` / `demo.sh reset` | yes | no | no |
| The binary: copied from another machine | no | yes | no. A file downloaded by a browser is quarantined: `xattr -d com.apple.quarantine seeded` (no password) |
| Getting the repository (seeds, `tools/demo`) | `git clone` | `git clone` or a zip | no |

So **both options ask for the password at least once**, for the Command Line Tools: `pages.py` and `demo.sh`'s
warm-up need `python3`, which a fresh Mac does not have without them. Option A also asks for it for Homebrew. Option
B asks only once if Postgres comes from Postgres.app on an administrator account.

## Building the binary for B

B needs a macOS build of the `seeded` example for the laptop's processor (Apple silicon: `aarch64-apple-darwin`).
Building that on Linux is not practical (it needs Apple's SDK). `.github/workflows/demo-binary.yml` builds it on
GitHub's standard macOS runner, free for this public repository (no secrets, no paid runner, nothing published).
It builds, from one commit:

- `cargo build --release -p server --features testkit --example seeded` for `aarch64-apple-darwin`;
- the product web app of one tenant (`spikes/s4-ui`, `npm run build:app -- --tenant <tenant>`), so the laptop needs
  no Node;
- a bundle with the binary (`bin/seeded`), the app (`app/`), `tools/demo`, the seed specs and a README with the run
  steps (`tools/demo/BUNDLE.md`), packed as `demo-laptop.tar.gz` (a tarball keeps the executable bits that a
  workflow artifact's zip drops).

**It is a testkit build**: dev tokens and the test API. It must never serve real data, and it is for the demo
laptop only. The artifact is kept 7 days.

### Trigger it

Manual only (`workflow_dispatch`): on GitHub, **Actions → demo-binary → Run workflow**, branch `main`, and the
tenant whose web app to build (default `oakridge-tutoring`). Or from a machine with the GitHub CLI and access to the
repository:

```sh
gh workflow run demo-binary.yml --ref main -f tenant=oakridge-tutoring
```

A cold build takes a while (Rust release build plus `npm ci`); the job stops after 60 minutes.

### Fetch it

On the run's page, **Artifacts → demo-laptop-testkit-<commit>** downloads a zip holding `demo-laptop.tar.gz`. Or:

```sh
gh run list --workflow demo-binary.yml --limit 1                       # the run id
gh run download <run-id> --name demo-laptop-testkit-<commit sha>       # writes demo-laptop.tar.gz here
```

Then on the laptop:

```sh
tar -xzf demo-laptop.tar.gz && cd demo-laptop
xattr -dr com.apple.quarantine .            # a browser download is quarantined: once, no password
export AP_UI_DIR="$PWD/app"
DEMO_BIN="$PWD/bin/seeded" tools/demo/demo.sh reset
tools/demo/offline.sh 120                   # during the Wi-Fi-off rehearsal
```

`README.md` in the bundle has the same steps, and `BUILD.txt` names the commit and tenant it was built from.

The bundle's `app/` is a fixture tenant's web app: the demo's own app is built from the agency's private pack on the
machine that has it and copied over as static files, replacing `app/`, then `demo.sh reset` restarts the server
(`AP_UI_DIR` is read once at start). The bundle's README, "The demo's own web app", has the steps. The workflow never
reads the private pack.

## To measure on the laptop

Run each step with `/usr/bin/time -l` (seconds and peak memory) and note the disk before and after with `df -h /`.
For example:

```sh
/usr/bin/time -l brew install postgresql@17
du -sh "$(brew --prefix)"                               # Homebrew and everything in it
du -sh /Library/Developer/CommandLineTools              # the Command Line Tools
/usr/bin/time -l cargo build --release -p server --features testkit --example seeded
du -sh target ~/.rustup ~/.cargo
/usr/bin/time -l tools/demo/demo.sh reset
tools/demo/offline.sh 120                               # with Wi-Fi off, during a full rehearsal
```

## Recommendation (before the decision)

**B**, if a binary can be built on another Mac or a CI runner before the demo. The laptop then never compiles, so it
needs no Rust and about 2 GB less disk, a change to the code cannot break the laptop's setup on the day, and the
setup has one password prompt instead of two. **A** is better if the code will still change in the days before the
demo: each change is a 13 s rebuild on the laptop, instead of a new binary to build and copy.
