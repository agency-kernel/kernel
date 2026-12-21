# Findings: kmod/remote-without-site

Same columns as [lessons.md](../lessons.md). A remote pair needs no site (ADR 022, orchestrator answer #5 item 2).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-remote-without-site-1 | An optional `site` attribute makes `resource.site in Role::"coordinator".scope` fail Cedar validation; a policy that skipped the check would let a site coordinator read every site-less record | A policy on an optional attribute tests `resource has site` first and grants nothing without it: a site-less remote pair is read by its parties, managers and remote coordinators only | `crates/server/tests/matching.rs` `a_remote_pair_without_a_site_is_read_only_by_its_people`; mutation `remote-pair-site-less-hidden-from-site-coordinators` | 022 | enforced |
| kmod-remote-without-site-2 | Dropping NOT NULL alone would also let an in-person pair or proposal lose its site | A record rule requires the site unless the mode is remote, on every writer (generic edge and matching) | same test; mutations `in-person-proposal-needs-a-site`, `in-person-pair-needs-a-site` | 022 | enforced |
| kmod-remote-without-site-3 | Series and sessions still carry their own required site (closed days, time zone): the sessions of a site-less remote pair are planned at a site the planner picks | Open: a site-less series needs the tenant's defaults for closed days and the time zone (mod-occurrences, another lane's area) | none yet | 022 | open |
