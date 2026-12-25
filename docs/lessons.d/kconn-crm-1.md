# Findings: kconn/crm-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-crm-sync part (a): the port, the gate, the simulator and the settings. Tests in
`crates/server/tests/crm.rs`; mutations in `tests/mutations.d/adapter-crm.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| crm-1 | A tenant value has four writers (the settings document, a draft's publish, a restore, the per-key setter): a confirmation asked by one would be missed by the others | A key declared `confirm` is checked where every tenant value is written; a writer that carries no confirmation cannot add a value | `a_sensitive_field_is_confirmed_by_name_and_the_trail_says_who`, `no_other_way_adds_a_sensitive_field`; mutation `crm-confirm-every-writer` | 041 | enforced |
| crm-2 | The blueprint's `internal` mark does not say what is sensitive: a pupil's kind of support is readable by lists on purpose | What may leave is a list of its own, each field stating `sensitive` | `the_crm_list_is_closed_and_says_what_is_sensitive`; mutation `crm-sensitive-choice` | 041 | enforced |
| crm-3 | A field the agency stops sending would stay in the CRM for ever | The caller gives the names sent last time; one no longer sent is emptied | `a_field_no_longer_sent_is_emptied`; mutation `crm-empties` | 041 | enforced |
| crm-3b | With its last field unticked the gate refused "nothing chosen" before it emptied anything: a birth date stayed in the CRM (rev6 #30) | A refusal for "nothing to send" comes after the question "is there something to take back" | `the_last_field_unticked_is_emptied_too`; mutation `crm-empties-the-last` | 041 | enforced |
