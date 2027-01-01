# Packs

An industry pack (ADR 019) is config and data on the core model: blueprints, i18n, access policies, config
values, messaging, targets, UI and module manifests. Layout of one pack directory:

```
<pack_id>/
  pack.yaml                 format pack/1, id (= the directory name), label, blueprints, modules
  blueprints/<entity>.yaml
  i18n/en.yaml              English labels: the reference, every key the pack names has one
  i18n/<lang>.yaml          other languages (BCP-47: fr, pt-BR, zh-Hant), optional and partial
  access/policies.cedar     config.yaml  messaging.yaml  schemas.yaml  targets.yaml  automations.yaml
  access/policies.d/<name>.cedar   more rules blocks, one file each, read after policies.cedar in file-name order
  access/grants.d/<area>.yaml      rights without a condition of their own: roles, actions, records, reach (unit or all)
  access/offers.d/<area>.yaml      the most an agency may give away in its own overlay: records, roles, actions, reach
  automations.d/<name>.yaml  messaging.d/<name>.yaml  i18n/<lang>/<name>.yaml   more entries, one file each (below)
  automations.lock          one line per automation version (ADR 008), required when the pack has automations
  metrics.yaml              measures (ADR 025): figures the kernel computes under each reader's own list access
  modules/<id>.yaml  ui/screens.yaml  ui/overlays.yaml  ui/pages/<page>.yaml
```

`core/` is not a pack: it holds the platform's registry, reason codes and their labels, shared by every pack.

**Folders beside the shared files** (`crates/manifest/src/pack_folders.rs`): a branch that adds an automation, a
message template, a reason code or labels adds its own file in the folder beside the shared file, never lines at the
end of a file other branches also append to. `automations.d/<name>.yaml` (format `automations/1`: `principals`,
`automations`), with the lock lines of its automations beside it in `automations.d/<name>.lock` (never in the shared
`automations.lock`); `messaging.d/<name>.yaml`, either a message entry (format `message/1`, `docs/messaging.md`, with
its `<name>.lock`) or a part of `messaging.yaml` (format `messaging/1`: `channels`, `purposes`, `templates`,
`audiences`; the pack-wide `recipient_locale`, `recipient_time_zone` and `person_names` stay in `messaging.yaml`), `core/reasons.d/<name>.yaml`
(format `reasons/1`) and `i18n/<lang>/<name>.yaml` (labels of `<lang>`, in a pack or in `core/`). A folder's files are
read after the shared file, in file-name order, and the pack is the same whichever file an entry sits in. An entry
declared in two files is refused, naming the folder file; a folder file not named `<name>.yaml` is refused, never
skipped. Only `automations.d/` and `messaging.d/` have `<name>.lock` files, each beside its `<name>.yaml` (a lock
without its file is refused, and so is an id and version locked twice); anywhere else, `access/policies.d/` included, a
`.lock` file is a misnamed file and refused. The shared files stay valid: entries already there move only once the branches written before the folders
have landed.

**Labels in other languages** (`crates/manifest/src/i18n.rs`): `i18n/<lang>.yaml` beside `en.yaml`, in a pack or in
`core/`. Each key must have an English label and use the same `{placeholders}`; a key a language lacks reads English.
Any other file name under `i18n/` is refused. `GET /v1/meta/{entity}?locale=<lang>` answers field, option, state and
command labels and refusal texts in that language (`fr-CA` reads `fr`); no locale, or one the pack has no file for,
reads English.

**When a person is erased** ([ADR 048](../docs/decisions/048-erase-a-person.md), `crates/manifest/src/erase.rs`): every
blueprint has an `erase:` block and does not load without a word on each of its fields. `contracts/starter/` has one
per kind of record.

```yaml
erase:
  of:                                  # one entry for each way a record belongs to someone; absent: to nobody
    - by: [beneficiary_id]             # who: a field with the person's id (record or actor)
      clear: [summary, homework]       # what goes: null, or the empty value of a required text or json
    - by: [author_id]                  # named by id only: nothing goes
  stays: [site_id, author_id, beneficiary_id, signed_at]   # every other field
```

`by` also takes `{ through: <reference field>, field: <field of that record> }` and `{ issuer: .., subject: .. }` (a
login). `delete: true` instead of `clear` removes the record; when every way deletes, leave `stays` out. `to: <state>`
beside `clear` closes the record at once, before the emptying: an offer nobody stands behind any more. The loader
refuses a `ref` to a person's record that no `by` names. It cannot tell that a text you list under `stays` names someone:
read each one, and ask whose record it is before you clear what someone else still needs. The erase itself is being built (ADR 048, part 3).

## In-repo and external packs

The packs in this directory are embedded at build time (`crates/manifest/build.rs`). The server also loads
**external packs** from the directories listed in `AP_PACKS_PATH` (colon-separated, one pack directory per entry,
`config/env.yaml`):

```sh
AP_PACKS_PATH=/srv/packs/pack_a:/srv/packs/pack_b server
```

Every pack, built-in or external, goes through the same validation (`Manifest::from_sources` with the same core
files, plus the automation lock), in `manifest::load_packs` (`crates/manifest/src/packs.rs`), before anything else at
start-up. The load is refused as a whole, and the server exits with code 2 and the reason, when:

- an entry is empty (`a::b`), missing, unreadable, not a directory, or has no `pack.yaml`: nothing is skipped;
- a pack id is used twice (two entries, or an external pack with a built-in pack's id), or differs from its
  directory name, or is `core`;
- an entity or table name is already defined by another loaded pack (built-in or external);
- a blueprint has a field its `erase:` block says nothing about;
- a blueprint's entity or table is a kernel entity (`manifest::KERNEL_TABLES`: `trail`, `jobs`, `tenants`...);
- any file fails the built-in validation (unknown file, untranslated label, bad CEL, unknown state...). Errors
  name the file by its real path.

`AP_PACKS_PATH` unset or empty: built-in packs only. Files other than `.yaml` and `.cedar` are not read (as for
built-in packs), so keep a pack in its own directory, not at the root of a repository with `.github/`.

Tests: `crates/manifest/tests/external_packs.rs` (fixture `tests/packs/facilities`, each refusal on a broken copy),
`crates/server/tests/startup.rs` (the server binary with good and refused pack sets),
`crates/fitness/tests/kernel_tables.rs` (`KERNEL_TABLES` equals the tables the kernel migrations create).

**Not yet:** the kernel serves one pack per process, the tutoring pack; external packs are validated at start-up
but no tenant runs on one. Running a tenant on an external pack needs one catalog per pack (and modules that do
not assume the tutoring blueprints).

## Dry run of a pack upgrade

Before a new version of a pack is deployed, `pack-upgrade-dry-run` says what it would do to one tenant's changes
(row bo-packs-versions, `crates/kernel/src/pack_upgrade.rs`). It writes nothing:

```sh
cargo run -p kernel --bin pack-upgrade-dry-run -- --candidate <pack dir> --changes <tenant-changes.json>
```

The current pack is the built-in pack of the same id, or `--current <pack dir>`. The export is a
`tenant-changes/1` JSON document: `values` (key to value), `unit_values` (unit id to key to value), `draft` (key
to value, `null` for a removal) and `overlay` (the live `screen-overlays/1` document). Each finding is one JSON line
with `kind`, a declared `upgrade.*` code and its parameters:
- `refused`: a stored value the candidate refuses (key removed, no longer settable at that level, now secret, out
  of range or not allowed, an unknown flow or a module set it refuses);
- `overlay_refused`: an overlay entry the candidate would refuse at publish (a hidden field became required);
- `stale`: an overlay entry naming something the candidate removed (applying the overlay skips it);
- `default_changed`: a key the tenant may set but does not, whose value for a tenant that sets nothing changes:
  the pack's own `config.yaml` value, else the core default (`upgrade.default_changed`), or its targeted values
  by site, audience or device (`upgrade.targeted_changed`). Platform values stored in the database are not read.

- `access_refused` with `upgrade.pack_access_refused`: the candidate's own access policies, on the tables and
  actions its added or changed policies name, do not translate for some role while the current pack's do (the
  table's readers would be refused once it is live). Blueprint-only changes are not checked (ADR 004 (a)).

Only what the upgrade changes is reported. Exit status 2 means a stored value is refused (the tenant must change it
before the upgrade) or the candidate's own policies are (it must not be deployed).

The operators run the same check on a running server (ADR 029). A pack has no version field: `GET /v1/platform/packs`
lists each loaded pack with its id, its origin (`built-in`, or the name of its `AP_PACKS_PATH` entry, never a server
path) and the `sha256:` digest of its own files, beside the server's contract version. Candidates come from
`AP_PACKS_CANDIDATE_PATH` (colon-separated pack directories, each the next version of a loaded pack, one per pack),
validated at start like any external pack and serving no tenant; unset, `candidates` is `null`.
`GET /v1/platform/packs/{id}/dry-run?tenant=<uuid>` reads that tenant's stored changes from its own tables (values,
unit values, open draft, live overlay) in one read-only transaction and answers the findings above as
`{kind, code, params}`. Every tenant runs the built-in pack, so an external pack's candidate is refused
(`platform.pack_not_run`, 409) rather than dry-run against a tenant that does not run it. It writes nothing, an audit row included, like the operators' other reads of one tenant's
config. No export route exists: the route reads the tables itself.

## Checking a private pack repository

A pack that must stay private (a customer's) lives in its own repository and runs this repository's pack checks
in its own CI, with no secret and no cross-repository token. Call the reusable workflow:

```yaml
# .github/workflows/packs.yml in the private pack repository
name: packs
on: [push, pull_request]
permissions:
  contents: read
jobs:
  packs:
    uses: agency-kernel/kernel/.github/workflows/pack-checks.yml@main
    with:
      packs: packs/my_pack # directories in the pack repository, ':' or one per line
```

It checks out the pack repository and runs the composite action `.github/actions/pack-checks`, which builds this
platform at that ref and runs `cargo run -p manifest --bin check-packs` with `AP_PACKS_PATH` set to the listed
directories: the same `load_packs` as server start-up, built-in packs included, so a duplicate id is caught too.

How it works without a token: to run an action, the runner downloads the action's whole repository, so the
platform source comes with it. For that, this repository's **Settings → Actions → General → Access** must allow
repositories of the organisation (it is private). That is a one-time setting by the owner, not a secret.

The workflow uses the action from `main`. To check against a pinned platform version, use the action directly
from a job of your own:

```yaml
    steps:
      - uses: actions/checkout@v4
      - uses: agency-kernel/kernel/.github/actions/pack-checks@<commit sha>
        with: { packs: packs/my_pack }
```

What it does not run: this repository's own tests and fitness scans (they cover the platform's code and in-repo
packs) and the leak check (a private pack may name its customer). This repository's CI runs the same action on
the fixture pack (`ci.yml`, step "pack checks action").
