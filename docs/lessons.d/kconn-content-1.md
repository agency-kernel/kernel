# Findings: kconn/content-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-learning-content: the port, the gate, the simulator and the route. Tests in
`crates/server/tests/content.rs`; mutations in `tests/mutations.d/adapter-content.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| content-1 | A button hidden from a role does not stop that role from asking the route | The gate checks the role before it reads anything else; the page only follows it | `a_role_without_the_right_never_gets_a_link`; mutation `content-role` | 043 | enforced |
| content-2 | A link that carries its own end is only as short as its signature is wide | The page and the end are both signed, with the agency's own key | `a_link_opens_the_page_of_the_class_and_closes_on_time`, `two_agencies_open_their_own_content_only`; mutations `content-link-expires`, `content-own-key` | 043 | enforced |
