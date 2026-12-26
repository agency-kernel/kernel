# Findings: kvid/f-ai-help-chat

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/kvid.yaml` (`scripts/mutate.sh --only <id>`); each was run on this
branch: its test passed unmutated and failed with the protection removed, with the assertion named in `fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kai-1 | The AI port (c-ai-port) had a gate and a declared `help_chat` feature but no way for a person to ask; the owner's limit (21 Dec) is that the help chat sends no pupil data, and no model may be called before an account exists | The help chat is asked through `POST /v1/help/chat` by whoever reads the agency's help (Cedar `view` on `Help`; a system cause or a non-member may not). The question is built from the request body alone: fixed platform instructions and the conversation the page sends, so no record, name or id can reach a prompt from the server. The route's gate holds the simulator only: a connection to a real provider answers `ai.not_connected` and nothing is sent. Off until the agency lists `help_chat` in `ai.features`. The body is read only after the sign-in and Cedar: a caller without a valid sign-in gets 401 whatever it sends, never a word about the body | `crates/server/tests/help_chat.rs` (all three), `help_chat::tests` (unit); mutations `kai-help-asks-cedar`, `kai-help-no-system-cause`, `kai-help-words-only`, `kai-help-known-speakers`, `kai-help-sign-in-first` (`crates/server/tests/platform.rs` `an_operator_token_opens_no_tenant_route`). No mutation adds a real provider: its run would send a request out | 010 | enforced |
