# Findings: kvid/assistant-allowed-values

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kaa-1 | The session assistant told the AI every closed choice of the fields `video.assistant.context` lists. A closed choice can still say something about a pupil (an absence's reason: `illness`), so the owner chose (28 Dec) an allowed list over "closed choice only". | What an agency lets an AI read is named value by value, and nothing by default: `video.assistant.allowed` lists each `<field>.<value>`; a value not named leaves its field out. A type rule ("only closed choices") narrows what may be named, it does not stand for the agency's choice; nor does a pack default: a pack ships no value in an AI's allowed list (the pre-review caught one that allowed every session kind and mode for every agency). | Unit `assistant` "a closed choice is told only when its value is allowed". Server `session_assistant`: a choice not allowed does not reach the provider. Mutations `kaa-choice-allowed-for-its-own-field`, `kaa-nothing-allowed-tells-no-choice`, `kaa-provider-gets-only-allowed-values`. | - | new |
