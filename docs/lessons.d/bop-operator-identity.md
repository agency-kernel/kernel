# Lessons from bo-operator-identity (ADR 029)

| Rule | Check | Status |
|---|---|---|
| Two sign-in doors at one identity provider: requiring your own audience is not enough, since a token can name several. Each verifier also refuses the other door's audience. | `crates/server/tests/platform.rs` sends a token of both audiences to every tenant and platform route; mutations `bop-platform-door-refuses-both-audiences`, `bop-tenant-door-refuses-both-audiences` | test |
| A closed list on a platform table has no blueprint: its database CHECK is compared with the operators' Cedar schema, its one source. | fitness H7 (`crates/fitness/tests/closed_lists.rs`) | fitness |
