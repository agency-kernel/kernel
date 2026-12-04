# Lanes landing

Lanes are coding sessions that push branches to a private transport repository. Until now an orchestrator session
moved each reviewed branch to this repository by hand: it squashed the branch, pushed it as the bot, opened the pull
request and pushed the approval tag. `land.py` does that step in a scheduled workflow, so a reviewed branch lands
without an orchestrator turn. The kernel merge queue (`tools/merge-queue/README.md`) still tests and lands every
change; this tool only feeds it.

## How a branch lands

1. The lane pushes `<lane>/<topic>` to transport and posts it for review.
2. An independent reviewer (a lane listed in `config.toml` `reviewers`) approves exactly one commit with an
   **annotated** tag on transport, the same name the kernel queue uses:

   ```sh
   git tag -a approved/<branch>/<sha12> <sha> -m 'reviewer: rev2
   tier: 2
   verdict: APPROVE'
   git push origin refs/tags/approved/<branch>/<sha12>
   ```

   An optional `title:` line sets the kernel commit's title. Otherwise the title is the subject of the branch's
   first commit.
3. `.github/workflows/lanes-landing.yml` runs every 10 minutes, and on dispatch. For each approval tag, oldest first,
   it checks the gates below. Then it builds **one** commit on kernel main: the tree of main merged with the branch,
   author and committer `agency-kernel-bot[bot]`, the lane's `Co-Authored-By` lines and a `Lanes-Approval: <sha12>`
   trailer, with session links dropped. It pushes that commit as `<branch>`, opens the pull request and pushes
   `approved/<branch>/<ported sha12>`.
4. The kernel merge queue runs its checks on that approval and lands it, or deletes the tag with its outcome.

## Gates

Each refusal is one row in the run summary, and the transport tag is kept: the next run decides again, so a fix
(a new approval, a config change) is picked up without any other step.

| Outcome | Why |
|---|---|
| `invalid` | not `approved/<branch>/<12 hex>`, a lightweight tag (it would read the lane's own commit message), a tag on another commit, or no `reviewer:`, `tier:` and `verdict: APPROVE` |
| `no-lane` | no lane in `config.toml` owns the branch prefix |
| `self-review` | the reviewer is the branch's own lane |
| `unknown-reviewer` | the reviewer is not in `reviewers` |
| `tier` | the tier is not in `tiers` |
| `stale` | the branch moved after the approval |
| `conflict` | the branch does not merge cleanly into kernel main |
| `merged` | main already has the change |
| `protected` | the change touches `protected` paths: workflows, hooks, the queue, the leak check, lane tools, this tool, and every file a required check takes its verdict from (`tools/ci`, `deny.toml`, licences, regen, contract, the mutation runner). The queue's checks run them from the merge commit, so a branch could switch its own checks off. The orchestrator lands those |
| `unowned` | the change touches a path outside the lane's `owns` |
| `already` | the kernel branch already holds this approval's port |
| `foreign` | a kernel branch of that name exists and the landing never wrote it (no `Lanes-Approval:` trailer): never overwritten |
| `full` | `max_in_flight` kernel approvals are waiting (every `approved/*` tag on the kernel counts) |
| `leak` | the leak check refuses the ported commit's added lines or its message |
| `ported` / `would-port` | pushed / everything passed, but the switch is off |

## Kill switch

The repository variable `LANES_LANDING`. If it is unset or anything but `on`, the job is skipped and spends no
minutes. `land.py` also pushes only when it is given `--live` **and** sees `LANES_LANDING=on`, so a dispatched run
of a changed workflow cannot push by accident. To stop landing, delete the variable. To check what would happen,
run it locally without `--live`:

```sh
python3 tools/lanes-landing/land.py run --transport <transport url> --kernel <kernel url> --repo "$(mktemp -d)"
```

## Owner setup (once)

- The workflow asks the kernel token for Contents and Pull requests write only, whatever the installation allows.
- The bot app (the one that pushes here today) is installed on this repository with Contents and Pull requests
  write (no Workflows: protected paths never land this way), and on the transport repository with Contents read
  only.
- Repository secret `LANDING_APP_KEY` (the app's private key). Variables `LANDING_APP_CLIENT_ID`,
  `LANES_TRANSPORT_REPO` (the transport repository's name, same owner), then `LANES_LANDING=on`.

## Why it runs here and not in transport

Transport is a private repository on the free plan, so it has no environments and no rulesets. A repository secret
there would reach any workflow a lane pushes on any branch, before any review. Here the key reaches only main's copy
of this workflow (schedule and dispatch run the default branch's file), which only reviewed, bot-pushed code
changes. The workflow is public, so its minutes are free. It also stays inert in the transport mirror: Actions is
off there, and the variable is unset.

## Trust limits

Every lane pushes to transport with the same credential, so transport cannot tell lanes apart: the `reviewer:` line
is a declaration, not a proof. That is why `tiers` is `[2, 3]`: tier 1 lands through the orchestrator until the owner
accepts the declaration for it too. The gates stop mistakes (a lane approving itself, a stale or wrong sha, a change
outside its paths), not a hostile lane. What a hostile approval could still reach is bounded: protected paths never
land this way, the leak check runs, and the kernel merge queue runs every check before main moves.

## Self-test

```sh
python3 tools/lanes-landing/selftest.py     # seconds, local bare repositories, no network; also a step of ci.yml
```

Every gate gets a planted approval that must be refused with its own outcome while nothing reaches the kernel
repository. The self-test also proves a clean approval's port (one commit on main, the bot identity, the merged tree,
the annotated kernel tag), the second run's `already`, a re-port after a new approval, the switch (unset, `off`,
`ON`, `true` stay dry runs), the in-flight cap and the workflow's walls (schedule and dispatch only, main only,
read-only `GITHUB_TOKEN`, nothing spliced into scripts). Mutations: ids `ll-*` in
`tests/mutations.d/tool-lanes-landing.yaml`.
