# Licence register

Every third-party component we use or plan to use, with its licence and what it obliges us to do when we run the
platform as a **paid, multi-tenant hosted SaaS**. Lesson [H12](lessons.md), guard [GO11](guards.md).

- **Checked:** 26 Nov 2026. Each licence was read from the component's own LICENSE / COPYRIGHT file (upstream
  repository, at the pinned tag where we pin one) or from package metadata (`cargo metadata`, the `license` field
  recorded in `package-lock.json`). OSI status is from the SPDX licence list (`isOsiApproved`). Nothing here is from
  memory; a row without a source is a gap.
- **Enforced by:** the licence gate, [`.github/workflows/licences.yml`](../.github/workflows/licences.yml), running
  [`tools/licences/gate.py`](../tools/licences/gate.py) with [`deny.toml`](../deny.toml) and
  [`tools/licences/gate.toml`](../tools/licences/gate.toml). See [How the gate works](#how-the-gate-works).
- This is an engineering register, not legal advice. Items marked **counsel** must be confirmed before the first sale.

## Rules

1. **No paid component without the owner's explicit yes.** That includes paid or "enterprise" editions and features of
   otherwise open-source projects (see the edition notes below). Today no paid component is in use.
2. **No licence that restricts selling a hosted SaaS enters unnoticed.** Anything outside the allow-list (AGPL, GPL,
   LGPL, BSL/BUSL, SSPL, FSL, Elastic, Commons Clause, CC, custom, unknown) fails the gate until an exception with a
   reason pointing to this file is added. Adding an exception is a decision: it goes through review like code.
3. **Never patch Zitadel.** It is AGPL-3.0: a modified version that users reach over the network must be offered to
   them as source (AGPL section 13). We run the unmodified upstream image and talk to it only through its API and its
   configuration (branding, login settings, actions as configured, not as code changes to Zitadel). The same rule
   applies to every AGPL service we might run (Lago, Unleash: see [Planned](#planned-components-adrs)). The decision,
   with what it allows and forbids, is [ADR 006, amendment of 27 Nov 2026](decisions/006-zitadel-identity.md#amendment-api-only-never-patched-forked-or-linked-27-nov-2026);
   gate check 5 enforces it (see [How the gate works](#how-the-gate-works)).
4. **Counsel check before sale** for: the self-hosted PowerSync edition we run, every AGPL service (Zitadel today),
   and Restate's Business Source licence (if Restate is adopted). Listed under [Counsel checklist](#counsel-checklist).
5. **Client-side code is distributed.** The web bundle and the mobile app ship third-party code to users' devices, so
   notice obligations (MIT, BSD, ISC, Apache-2.0 NOTICE files, MPL-2.0 source availability) apply to them even though
   server-side SaaS use triggers none. Each client build must carry a generated third-party notices file (to build
   when the first client ships; noted in the counsel checklist).
6. A new component is added to this file **in the same branch** that introduces it (ADR 017: "listed in the
   dependency register"). Libraries are covered by the gate; services, images and tools are rows here.

## Allow-list

The gate accepts these licences without an exception (one list, in `deny.toml`, read by both the Rust and npm checks):

| Licence (SPDX) | OSI | Obligation when running a hosted SaaS | Obligation when code ships to clients |
|---|---|---|---|
| MIT, ISC, BSD-2-Clause, BSD-3-Clause, Zlib | yes | none | keep copyright and licence notice |
| Apache-2.0 | yes | none | keep licence, copy NOTICE file if any, mark modified files |
| Apache-2.0 WITH LLVM-exception | yes (Apache-2.0 + SPDX exception) | none | as Apache-2.0, except that portions embedded in compiled output need not carry the notices (sections 4(a), 4(b), 4(d) waived); the second clause only matters for GPLv2 combinations |
| Unicode-3.0 | yes | none | keep notice (Unicode data tables) |
| MPL-2.0 | yes | none | file-level copyleft: if we ship a modified MPL file, publish that file's source; unmodified use only needs a notice saying where the source is |
| PostgreSQL | yes | none | keep notice |

`Apache-2.0 WITH LLVM-exception` is the one addition to the list we were given: it is Apache-2.0 with a permission
added, used by wasmtime, cranelift and their 31 internal crates plus `ar_archive_writer`. Listing 32 crates as
exceptions would hide the real exceptions; widening Apache-2.0 by a permission-only exception changes no obligation.

An SPDX expression passes when it is satisfiable from the list: `MIT OR GPL-3.0` passes (we elect MIT),
`MIT AND GPL-3.0` fails.

## Services, images and tools in use

| Component | Version (pinned) | Where | Licence | Source checked | OSI | Obligations for a paid SaaS |
|---|---|---|---|---|---|---|
| PostgreSQL | `postgres:17` (CI, S1), `17.11` (S3), `17.10-alpine` (S7) | database (ADR 002), CI service | PostgreSQL | upstream `COPYRIGHT` | yes | none for hosted use; keep notice if redistributed |
| PgBouncer | Debian trixie package, **not pinned** | S1 pooler image (`spikes/s1-rls/pgbouncer`) | ISC | upstream `COPYRIGHT` | yes | none for hosted use. Pin the version when it leaves the spike |
| Zitadel | `zitadel:v4.20.6` | identity (ADR 006), S7 | **AGPL-3.0-only**; `proto/` and docs Apache-2.0; `apps/login/`, `packages/zitadel-client/`, `packages/zitadel-proto/` MIT | `LICENSE` and `LICENSING.md` at tag `v4.20.6` | yes | Unmodified and used through its API: no source to publish. **Never patch it** (rule 3). If ever modified, the modified source must be offered to every user who reaches it. **counsel** |
| PowerSync service (self-hosted Open Edition) | `powersync-service:1.29.1` (official image, as pinned in `spikes/s3-offline/compose.yaml`) | offline sync (ADR 016), S3 | Apache-2.0 | `LICENSE` at tag `v1.29.1`; `service/package.json` `"license": "Apache-2.0"` | yes | none beyond notices for hosted use. **counsel** before sale (rule 4). A paid or hosted edition needs the owner's yes (rule 1) |
| PowerSync client SDKs | `@powersync/react-native` 2.4.1, `@powersync/react` 2.2.1, `@powersync/node` 1.3.1 | S3 app and tests | Apache-2.0 | `package-lock.json` metadata | yes | ships in the mobile app: notices (rule 5) |
| Mock OAuth2 server | `mock-oauth2-server:7.0.1` (as pinned in `spikes/s7-identity/compose.yaml`) | S7 test identity provider only, never in production | MIT | `LICENSE.md` at tag `7.0.1` | yes | none (test only) |
| Playwright | `playwright` 1.65.1 (S7), `@playwright/test` 1.64.0 (S4), the official Playwright runner image v1.65.1 (S7) | browser tests only | Apache-2.0 | upstream `LICENSE`; `package-lock.json` metadata | yes | none (test only, not shipped). The runner image also bundles browsers and an Ubuntu base under their own licences; it is used in CI only, never shipped |
| Node.js base image | `node:24.11-alpine` | S7 `tx` helper image | not checked (runtime image, spike only) | — | — | gap: check before any Node service ships |
| Debian base image | `debian:trixie-slim` | S1 PgBouncer image | not checked (OS image, spike only) | — | — | gap: OS packages are mostly GPL; running them is fine, redistributing images is not planned |

## Planned components (ADRs)

| Component | ADR | Version | Licence | Source checked | OSI | Obligations and limits for a paid SaaS |
|---|---|---|---|---|---|---|
| NATS server (JetStream) | 007 | not chosen | Apache-2.0 | upstream `LICENSE` (HEAD) | yes | none for hosted use |
| NATS Rust client (`nats.rs`) | 007 | not chosen | Apache-2.0 | upstream `LICENSE` (HEAD) | yes | none |
| **Restate server** | 008 | not chosen | **BSL 1.1 (Business Source License)**, each release converts to Apache-2.0 four years after it | upstream `LICENSE` (HEAD) | **no** | See [Restate](#restate-business-source-licence). Allowed for our use as written, but it is not open source and the use grant forbids one SaaS shape. **counsel** |
| Restate SDKs (Rust, TypeScript) | 008 | not chosen | MIT | `sdk-rust` and `sdk-typescript` `LICENSE` (HEAD) | yes | none |
| DuckDB | 013 | not chosen | MIT | upstream `LICENSE` (HEAD) | yes | none |
| DuckDB Rust crate (`duckdb-rs`) | 013 | not chosen | MIT | upstream `LICENSE` (HEAD) | yes | none |
| Electric (sync service) | 016 (fallback) | not chosen | Apache-2.0 | upstream `LICENSE` (HEAD) | yes | none |
| pgvector | 002 | not chosen | PostgreSQL | upstream `LICENSE` (HEAD) | yes | none |
| LiveKit server | architecture (first adapter) | not chosen | Apache-2.0 | upstream `LICENSE` (HEAD) | yes | none |
| **Lago** (usage billing) | 017 | not chosen | **AGPL-3.0** | upstream `LICENSE` and README (HEAD) | yes | Same rule as Zitadel: run unmodified, use the API only. **counsel**. Paid features need the owner's yes |
| **Unleash** (feature flags) | 017 | not chosen | **AGPL-3.0-or-later** (server `package.json`, v8.3.1 at HEAD) | upstream `LICENSE` and `package.json` (HEAD) | yes | Same rule as Zitadel. ADR 017 lists it as a reusable commodity without noting AGPL. Enterprise edition is paid: owner's yes |
| **Meilisearch** (search, later) | 017 | not chosen | `MIT AND OpenLDAP AND BUSL-1.1`: core MIT, LMDB connector OpenLDAP, **Enterprise Edition parts BUSL-1.1** | upstream `LICENSE` (HEAD) | mixed (BUSL no) | Use only a build without the Enterprise Edition parts, or decide on BUSL with counsel. Owner's yes for any EE feature |
| **Novu** (message delivery, to evaluate) | 017 | not chosen | MIT outside `enterprise/`; **`enterprise/packages` under a proprietary licence** | upstream `LICENSE-MIT`, `LICENSE-ENTERPRISE` (HEAD) | mixed (proprietary no) | Only the MIT part, with the enterprise packages excluded; the proprietary part needs the owner's yes |

Planned rows are re-checked at the pinned tag when the component is adopted.

## Restate: Business Source licence

Read from the `LICENSE` file at the head of the Restate server repository on 26 Nov 2026.

- **It is a Business Source License 1.1, not an open-source licence** (BUSL-1.1 is not OSI approved). Change Date:
  four years after each release; Change License: Apache-2.0. The SDKs are MIT and are not affected.
- **Additional Use Grant:** any use is allowed **except** a *"Public Restate Platform Service"*: a managed service
  that lets third parties (other than the licensee's employees and contractors) access Restate's APIs (all ports and
  protocols it exposes) and **register their own service deployments and invoke them through that service**.
- **Explicitly allowed:** production deployments that invoke services or workflows written by us; internal
  deployments where only we reach Restate's APIs; and a publicly exposed workflow platform that offers an abstraction
  layer (GUI builder, DSL or own API) as long as the way a customer specifies workflows, adds a workflow implementation
  and starts an invocation **does not directly use the Restate APIs**.
- **Explicitly forbidden:** a managed service where third-party developers register their own Restate service
  endpoints and invoke them through it.
- **What that means for us:** tenant automations are declared in blueprints and run by our own workflow code
  (ADR 008, ADR 024), so the plan as written is inside the grant. The limits that follow, to keep in ADR 008's design:
  tenants and plugin authors never get a Restate endpoint, admin port or ingress URL; tenant plugins (ADR 009, WASM)
  run inside our services, never as Restate service deployments they register; no tenant-facing API passes Restate
  calls through. **counsel** to confirm before sale, and again if plugins or a public automation API are added.

## Zitadel: AGPL network clause

AGPL-3.0-only for the server (tag `v4.20.6`, `LICENSE` and `LICENSING.md`). Our position: we run the official,
unmodified image as a separate service and integrate only through its HTTP/gRPC API, OIDC and configuration, so we
have no modified version to offer. What breaks that position, and is therefore forbidden: forking or patching the
server, building our own image from modified sources or deriving one from the official image, vendoring its source,
or linking its code into ours. Decided in [ADR 006](decisions/006-zitadel-identity.md#amendment-api-only-never-patched-forked-or-linked-27-nov-2026)
and enforced by gate check 5 (below). The MIT login app
(`apps/login/`) and the Apache-2.0 API definitions (`proto/`) are not AGPL. The upstream licensing note itself
recommends legal review: **counsel**.

## PowerSync: self-hosted edition

We run the self-hosted Open Edition image `powersync-service:1.29.1` (official image, as pinned in `spikes/s3-offline/compose.yaml`). Its `LICENSE` at tag `v1.29.1` is
Apache-2.0 and the service package metadata says `Apache-2.0`; the client SDKs in our lockfiles are Apache-2.0.
Running it inside a paid SaaS needs no licence fee on that basis, but ADR 016 already leaves "counsel confirmation
still open": **counsel** before sale. Any hosted or paid PowerSync offering is a paid component: owner's yes.

## Rust crates

Resolved with `cargo metadata` (all features, all targets, dev-dependencies included) on 26 Nov 2026.

| Workspace | Lockfile | Third-party crates | Licence result |
|---|---|---|---|
| kernel workspace (root) | `Cargo.lock` | 305 | all within the allow-list (gate passes) |
| S5 WASM spike | `spikes/s5-wasm/Cargo.lock` | 279 | all within the allow-list (gate passes) |
| together (unique name and version) | | 411 | |

**The committed root `Cargo.lock` is stale**: it lists 234 packages and lacks crates the workspace now uses (axum,
cel-interpreter, jsonwebtoken and about 80 more). Cargo refreshes it on every build, so the versions below are the
ones resolved today; the gate checks the resolved graph, not the stale file. Fixing the lockfile is left to the
branch that owns the workspace (see [Open points](#open-points)).

Direct dependencies of the root workspace (version resolved, licence from crate metadata):
axum 0.8.9 (MIT), bytes 1.12.2 (MIT), cedar-policy 4.15.0 (Apache-2.0), cel-interpreter 0.10.0 (MIT),
chrono 0.4.45 (MIT OR Apache-2.0), deadpool-postgres 0.14.2 (MIT OR Apache-2.0), jsonwebtoken 10.4.0 (MIT),
rrule 0.14.0 (MIT OR Apache-2.0), serde 1.0.229, serde_json 1.0.154 (MIT OR Apache-2.0), serde_yaml_ng 0.10.0 (MIT),
sqlparser 0.64.0 (Apache-2.0), thiserror 2.0.21 (MIT OR Apache-2.0), tokio-postgres 0.7.18 (MIT OR Apache-2.0),
tower 0.5.3 (MIT), uuid 1.29.3 (Apache-2.0 OR MIT); dev only: chrono-tz 0.10.4, http-body-util 0.1.5,
proptest 1.12.0, rand 0.8.8, tokio 1.54.1 (all MIT or MIT OR Apache-2.0).

Direct dependencies of S5: wasmtime 51.0.0 (Apache-2.0 WITH LLVM-exception), cedar-policy 4.15.0 (Apache-2.0),
wit-bindgen 0.63.0, anyhow 1.0.105, serde 1.0.229, serde_json 1.0.154, sha2 0.10.9 (MIT OR Apache-2.0 variants).

Transitive crates whose licence is not plain MIT / Apache-2.0 (all pass; listed so a reviewer sees them):

| Licence expression | Crates | Note |
|---|---|---|
| Apache-2.0 WITH LLVM-exception | wasmtime 51.0.0 and its internal crates, cranelift-* 0.138.0, pulley-* 51.0.0, regalloc2, target-lexicon, ar_archive_writer | see Allow-list |
| BSD-3-Clause | antlr4rust 0.3.0-rc2 (CEL parser), curve25519-dalek, ed25519-dalek, subtle, zstd, zstd-safe | notice |
| MIT AND BSD-3-Clause | matchit 0.8.4 (axum router) | notice |
| (MIT OR Apache-2.0) AND Unicode-3.0 | unicode-ident, unicode-normalization, unicode-properties | notice |
| (Apache-2.0 OR MIT) AND BSD-3-Clause | encoding_rs | notice |
| BSD-3-Clause AND BSD-2-Clause | zstd-sys | notice |
| MPL-2.0 | option-ext 0.2.0 (S5) | file-level copyleft; unmodified |
| Zlib | foldhash 0.2.0 | notice |
| GPL-2.0-only OR BSD-3-Clause | ittapi, ittapi-sys (wasmtime profiling) | we elect BSD-3-Clause |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | r-efi | we elect MIT |
| Unlicense OR MIT | memchr, aho-corasick, jiff*, byteorder, walkdir, same-file, termcolor, winapi-util | we elect MIT |
| Apache-2.0 OR BSL-1.0 (Boost) | ryu, whoami, wasite | BSL-1.0 here is the Boost licence, not the Business Source licence |
| others with an allowed OR branch | zerocopy, fiat-crypto, tinyvec, objc2-*, mach2, wasi, rustix, linux-raw-sys, wasm-tools crates | pass on MIT or Apache-2.0 |

### Spikes without a lockfile

`spikes/s1-rls/client`, `spikes/s1-rls/client2` and `spikes/s2-cedar` have no `Cargo.lock` and sit inside the root
workspace directory without being members, so cargo refuses to build them in place. They are spike tools, never
shipped. Licences resolved by hand on 26 Nov 2026 (a copy with an empty `[workspace]`, `cargo deny check licenses`):

| Spike | Direct dependencies | Result |
|---|---|---|
| S1 client | tokio 1.54.1, sqlx 0.8.6, uuid, chrono, rand, hdrhistogram 7.6.0, md5 0.7.0, serde_json, anyhow | all within the allow-list |
| S1 client2 | tokio 1.54.1, tokio-postgres 0.7.18, uuid, chrono, rand, hdrhistogram 7.6.0, md5 0.7.0, serde_json, anyhow | all within the allow-list |
| S2 Cedar | cedar-policy 4.15.0, rusqlite 0.32.1 (MIT; `bundled` feature builds SQLite from source), rand, serde_json, anyhow | all within the allow-list (ar_archive_writer: LLVM exception) |

They are listed under `[[uncovered]]` in `tools/licences/gate.toml`; the gate fails on any other project without a
lockfile. Committing a lockfile (or excluding them from the root workspace) removes the entry.

## npm packages

From the `license` field npm records in each `package-lock.json` (lockfile version 3), 26 Nov 2026.

| Lockfile | Packages | Main direct dependencies |
|---|---|---|
| `spikes/s3-offline/app/package-lock.json` | 486 | expo 58.0.26, react-native 0.88.1, react 19.3.0 (MIT); @powersync/react-native 2.4.1, @powersync/react 2.2.1 (Apache-2.0); op-sqlite 18.2.5 (MIT) |
| `spikes/s3-offline/package-lock.json` | 27 | @powersync/node 1.3.1 (Apache-2.0), better-sqlite3 13.2.0, pg 8.23.1 (MIT), yaml 2.9.1 (ISC) |
| `spikes/s4-ui/package-lock.json` | 543 | expo 57.0.34, react-native 0.86.3, react-native-web 0.21.4, react 19.2.3, vite 8.3.8, zod 4.6.7, a CEL evaluator (`cel-js` 8.0.0) (MIT); @playwright/test 1.64.0, typescript 6.0.3 (Apache-2.0) |
| `spikes/s7-identity/tests/package-lock.json` | 2 | playwright 1.65.1 (Apache-2.0) |
| `spikes/s7-identity/tx/package-lock.json` | 15 | jose 6.2.18, pg 8.23.1 (MIT) |

645 unique packages: MIT 557, ISC 25, Apache-2.0 21, MPL-2.0 12 (lightningcss and its platform
binaries), BlueOak-1.0.0 9, BSD-3-Clause 8, BSD-2-Clause 4, MIT OR CC0-1.0 2 (type-fest), Unlicense 2,
MIT OR Apache-2.0 1, BSD-3-Clause OR GPL-2.0 1 (node-forge: we elect BSD-3-Clause), Python-2.0 1, CC-BY-4.0 1, 0BSD 1.
No GPL-only, AGPL, BSL, SSPL, FSL or unknown licence.

Added since (row k-call-controls, 24 Dec 2026), to `spikes/s4-ui`: `@livekit/track-processors` 0.9.1 and
`@mediapipe/tasks-vision` 0.10.14 (Apache-2.0; neither ships a NOTICE file), and the type packages
`@types/dom-mediacapture-transform` 0.1.12 and `@types/dom-webcodecs` 0.1.19 (MIT, build only). The first two run in
the call page, and the build copies MediaPipe's wasm (`vision_wasm_*`) next to the app: shipped to users' devices,
so their notices go in the client's notices file (rule 5).

### Rust exceptions

Accepted in `deny.toml`, one entry for each crate:

| Crate | Licence | OSI | Why acceptable | Obligation |
|---|---|---|---|---|
| quoted_printable (via lettre, the SMTP library) | 0BSD | yes | permissive, as jsc-safe-url and tslib below | none |

### npm exceptions

Licences outside the allow-list, accepted in `tools/licences/gate.toml` (matched on package and exact licence
string, or on the licence string alone for BlueOak):

| Package(s) | Licence | OSI | Why acceptable | Obligation |
|---|---|---|---|---|
| graceful-fs, minimatch, glob, minipass, path-scurry, lru-cache, sax, nonrecursive-glob-match (9 package versions) | BlueOak-1.0.0 | yes | permissive, includes a patent licence (licence text, SPDX) | keep the notice where shipped |
| big-integer, stream-buffers | Unlicense | yes | public-domain dedication | none |
| jsc-safe-url, tslib | 0BSD | yes | permissive | none |
| argparse | Python-2.0 | yes | permissive (PSF licence), build tooling | keep the notice where shipped |
| caniuse-lite | CC-BY-4.0 | **no** (data licence, not software) | browser-support data used by build tools to pick targets | attribution if the data itself is shipped; it normally is not |
| mdn-data | CC0-1.0 | **no** (public-domain dedication, not reviewed by OSI) | CSS reference data that css-tree reads, pulled in by react-native-svg for the native icons; a public-domain dedication with a fallback licence, no conditions | none |

## GitHub Actions

Actions run our code with the repository's token, so they are dependencies like any other. Check 6 of the gate
lists every action and reusable workflow a tracked workflow or action names in `uses:` (local `./` paths excepted)
and fails on one missing from `[[actions]]` in `tools/licences/gate.toml`, on a licence outside the allow-list, and
on an entry without a reason pointing here. The licence is read from the action's own LICENSE file at the version in
use. In use today: `actions/checkout`, `actions/cache`, `actions/setup-node`, `actions/upload-artifact`, `actions/download-artifact` (MIT, GitHub), `dtolnay/rust-toolchain`
(MIT), `opentofu/setup-opentofu` (MPL-2.0, file-level copyleft, used unmodified) and `terraform-linters/setup-tflint`
(MIT) for `infra.yml`, and this organisation's own pack-checks action (`own = true`). `Swatinem/rust-cache` (LGPL-3.0) was replaced
by `actions/cache` for that reason (`.github/actions/rust-cache`).

## Vendored data (icon sets)

Shapes copied from icon packages into the tree as data: no package dependency, so no lockfile row for the gate to
read. Each is listed here with its licence (on the allow-list) and keeps its notice at the top of the file, as the
licence requires; `spikes/s4-ui/test/unit/icon-sets.test.ts` fails when a set file loses its notice or its row here.
Only icons we ship are copied (the registry's names), and only from MIT or ISC sets.

| Set | Source | Licence | File (notice at the top) | Obligations |
|---|---|---|---|---|
| `default` | Lucide, `lucide-static` 0.460.0 | ISC | `spikes/s4-ui/runtime/src/registry/icons.ts` | keep the notice |
| `outline` | Ionicons 7.4.0, `*-outline` icons | MIT | `spikes/s4-ui/runtime/src/registry/icon-outline.ts` | keep the notice |

## Vendored model (call background)

The call's background (row k-call-controls) cuts the person out of their camera picture with a segmentation model the
app serves itself. It is a file in the tree, not a package, so no lockfile row covers it; it is listed here.

| What | Source | Licence | Where | Obligations |
|---|---|---|---|---|
| `selfie_segmentation.tflite`, **modified** (metadata added, weights unchanged) | npm `@mediapipe/selfie_segmentation` 0.1.1675465747 (Google) | Apache-2.0 | `spikes/s4-ui/web/vendor/selfie-segmentation/` (licence text in `LICENSE`, source, hashes, change and rebuild script in `README.md`) | keep the licence; mark the change (section 4(b): the README says what was changed); ship the notice with the client |

## Vendored fonts

A look serves its font itself: a file in the tree, not a package, so no lockfile row covers it. OFL-1.1 is not on the
allow-list; it is accepted here for this font only. A row is added for each font (`spikes/s4-ui/test/unit/look.test.ts`
fails for a font of a look without its row and hash here).

| What | Source | Licence | Where | Obligations |
|---|---|---|---|---|
| Schibsted Grotesk, `schibsted-grotesk-latin-wght-normal.woff2`, unchanged (sha256 `c3d28e415a65f0111b8450ec71ee2873b772c9f308b434c6238e6c5475399f70`) | npm `@fontsource-variable/schibsted-grotesk` 6.0.0 (Schibsted-Grotesk Project Authors, 2023) | OFL-1.1, no reserved font name | `spikes/s4-ui/fixtures/core/fonts/` | the copyright and licence travel with every copy: the build puts `LICENSE-schibsted-grotesk.txt` beside the font; never sold by itself; a changed font stays under the OFL |
| Schibsted Grotesk for the phone app, five weights, unchanged (sha256 400Regular `a303a1b3e12ebda6910fdef95b6ac59cf32b23e514444aa82eeafb2ab5e890c7`, 500Medium `1e20e65bbb74c7308a67f5fca23920ab6ab51dba6862b57d6f34fd0e4f8c97e9`, 600SemiBold `f4d582f7a62265e056d368ddb1490f0b88299f5e4740770e20b32b3bd5caf1fc`, 700Bold `fd4015af28460f42effd37ce7a34b9e7d1c84c078e89db5c01f88b7b388d8314`, 800ExtraBold `b6a03a638c2c92179b187d558ebdbc78a8f8cc0732ccb8fa17a10635af0d4997`) | npm `@expo-google-fonts/schibsted-grotesk` 0.4.2 (the same authors) | OFL-1.1, no reserved font name | `spikes/s4-ui/native/assets/fonts/` | as above; the iOS and Android apps carry the fonts and cannot carry the text beside them, so the client's notices (rule 5) must give the text of `LICENSE-schibsted-grotesk.txt` |

## How the gate works

- `deny.toml` holds the allow-list and the Rust exceptions. `cargo deny check licenses` runs for every tracked
  `Cargo.lock`, with all features and all targets, dev-dependencies included (`include-dev = true`: cargo-deny
  skips them by default, and a GPL test dependency then passes unseen). Every `[[licenses.exceptions]]` entry
  needs a `# reason:` comment pointing to this file; `gate.py` refuses one without it (cargo-deny's schema has no
  reason field and refuses unknown keys, which is also why npm settings live in `gate.toml`).
- `tools/licences/gate.toml` holds npm exceptions and projects without a lockfile (`[[uncovered]]`), each with a
  reason pointing to this file.
- `gate.py` evaluates every package of every tracked `package-lock.json` as an SPDX expression against the same
  allow-list. A missing licence, `SEE LICENSE IN ...`, or a pre-npm-7 lockfile fails.
- **Coverage**: every tracked `Cargo.toml` and `package.json` must belong to a lockfile (workspace member, or listed
  by an npm workspace lock), or be listed under `[[uncovered]]`. A new project cannot bring dependencies in unchecked.
- `tools/licences/selftest.py` is the mutation check: it builds throw-away repositories with the real `deny.toml`
  and requires the gate to pass on clean input and fail, for the expected reason, on a GPL dev-dependency (Rust, from
  a crate outside the workspace, and npm), AGPL, BUSL, SSPL, `MIT AND GPL`, a missing licence, an exception without a reason, a project without a
  lockfile, the API-only cases of check 5 and the Actions cases of check 6 (unlisted, copyleft, composite, reusable
  workflow, no reason).
- **API-only services** (check 5, [ADR 006](decisions/006-zitadel-identity.md#amendment-api-only-never-patched-forked-or-linked-27-nov-2026),
  rule 3): each `[[api_only]]` entry in `gate.toml` names an AGPL service, its source repository, its official
  images and the name that marks it (`image_names`). The gate fails on a repository or registry path of that name
  under any owner (fork, source dependency, submodule, source archive, self-built image), except an official image
  and, if `release_downloads` is set, an exact release download. It also fails on a non-official image named by key,
  a container build or push naming the service, a Dockerfile `FROM` or `--from` of it (`ARG` defaults resolved), AGPL
  licence text or SPDX headers, binaries and archives containing the name, and archives it cannot read. Only
  `docs/**/*.md` and named files are exempt; an empty config fails. The ADR lists what the heuristic cannot see. The
  self-test plants each case with the real `gate.toml`. Because a vendored copy needs no manifest change, `ci.yml`
  runs `selftest.py --api-only` and `gate.py --api-only` on every change; they take a few seconds.
- CI runs the self-test and the gate on any change to a `Cargo.lock`, `Cargo.toml`, `package-lock.json`,
  `package.json`, `deny.toml`, the gate or any workflow or action, and weekly (Monday 05:17 UTC; scheduled runs use the default branch).
  No build and no database: it only reads metadata, so a run takes minutes at most.
- Run locally: `python3 tools/licences/gate.py` and `python3 tools/licences/selftest.py` (needs cargo-deny 0.22).

## Counsel checklist

Before the first sale:

1. Zitadel (AGPL-3.0) run unmodified as a separate service, used through its API: confirm no source obligation.
2. PowerSync self-hosted Open Edition (Apache-2.0) inside a paid SaaS: confirm, as ADR 016 asks.
3. Restate (BSL 1.1), if adopted: confirm our design stays outside "Public Restate Platform Service", including
   plugins and any public automation API.
4. Lago and Unleash (AGPL), Meilisearch (BUSL-1.1 Enterprise Edition parts), Novu (proprietary enterprise packages),
   if adopted: confirm the edition and the rule "unmodified, API only".
5. Third-party notices shipped with the web bundle and the mobile app (rule 5).

## Open points

- The root `Cargo.lock` is stale (see [Rust crates](#rust-crates)); CI builds without `--locked`, so it never notices.
- `spikes/s1-rls/client`, `client2` and `spikes/s2-cedar` cannot be built in place (inside the root workspace
  directory, not members, no `[workspace]` of their own).
- ADR 008 chooses Restate and ADR 017 lists Lago and Unleash without recording that they are BSL and AGPL; those ADRs
  should link to this register when they are next amended.
- PgBouncer and the Node and Debian base images are not pinned or not checked (spike only).
