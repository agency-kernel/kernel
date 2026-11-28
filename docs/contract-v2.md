# Contract v2

- **Status:** frozen with branch `feat/commands-as-config` (planning step 10, PR 39), on top of v1.
- **Frozen files:** `contracts/v2/surface.txt` and `contracts/v2/http.json` (changed), `contracts/v2/http-modules.json`
  (copied from v1 unchanged), with their digests in `contracts/frozen.yaml`.
- **Checks:** the same as v1 ([contract-v1.md](contract-v1.md), header and §5).

Everything in v2 is additive: files and clients written against v1 keep loading and behaving the same. No file
format string changes (`blueprint/1`, `automations/1` stay), because no key is removed, renamed or made required.

## What changed

| Shape | Change | Who must follow |
|---|---|---|
| Automation triggers (`Trigger`, `automations.yaml`) | New variant `command_run: { entity, commands }`: fires when one of the named blueprint commands runs on a record, whether or not its state changes. Checked at load (declared commands of the entity, non-empty, no repeats) | Packs that want a message on a command (the move) rather than on a field change. Tools that read `automations.yaml` must accept the new key |
| Job events (`EventKind`, `JobEvent`, the `jobs.event` column and an automation's `event` variable) | New kind `command_run` and an optional `command` field naming the command | Automation conditions may read `event.command`. Readers of `jobs.event` must accept the new kind |
| Record rules (`RuleDecl`, blueprint `rules`) | Optional `on_set: [fields]`: the rule is checked only on a write that sets one of those fields (a create sets them all), and it is not checked again when a related record changes. Without it a rule is an invariant, as in v1 | Packs that check who a field names (eligibility) at the moment it is set. Tools that read blueprints must accept the new key |
| Reason codes (`packs/core/reasons.yaml`) | New: `command.replay_mismatch` (422), `command.replay_key_invalid` (422, `max`), `occurrence.already_started`, `occurrence.move_to_past`, `occurrence.same_slot`, `engagement.same_referent` (409, `command`), `occurrence.cancelled` (409), `engagement.provider_not_eligible`, `engagement.referent_not_eligible` (422) | Clients that map codes to texts (labels `reason.<code>` are in the core i18n) |
| Command route answer (`POST /v1/commands/...`, `http.json`) | New key `replayed` (bool) beside `dry_run` and `record`: true when the answer is a replay of an earlier keyed command | Clients that read the answer strictly |

Also new on the wire, not a frozen shape: a command request on `/v1/commands/...` or `/v1/records/.../{command}`
may carry `Idempotency-Key`. A repeat with the same key within `command.replay_window_minutes` answers the first
result and does nothing (`command.replay_window_minutes` and `command.replay_key_max_length` are declared config).

The check itself changed: v1's snapshot of the command route kept only its `dry_run` and `record` keys, so a new
key in that answer went unseen (that is how `replayed` first passed). The snapshot now keeps every envelope key.

## Open items

Those of v1 §6 still hold. O10 (the check cannot tell additive from breaking, so every change is a version)
caused this bump: all five changes above are additive. O1 (fold the command route into the records edge) still stands.
