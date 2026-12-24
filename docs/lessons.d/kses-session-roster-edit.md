# Findings: kses/session-roster-edit (k-session-roster-edit: who is on a session)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rost-1 | A guard cannot read a setting, so "may this tutor change the roster" had no place in the pack | A right that is a setting is asked by the module, and nothing but the module makes the write (`module_only`) | `a_tutor_changes_a_roster_only_with_each_right`; mutations `roster-right-to-add`, `roster-provider-in-person-only`, `roster-provider-learners-only` | - | enforced |
| rost-3 | A report already validated would have gained a pupil it says nothing about | A session's people are fixed once its report is validated or signed | `a_validated_report_closes_the_roster`; mutations `roster-validated-report-is-fixed`, `roster-signed-report-is-fixed` | - | enforced |
| rost-6 | "This and following" could reach the sessions before | An addition from a session on never reaches an earlier one | `this_and_following_only_adds`; mutation `roster-following-from-here` | - | enforced |
| rost-9 | The limit on a session's own tutor compared the tutor with the person acted for, while the access rules decide for the signed-in person: a tutor who is a guardian too got round it by acting for their child | A limit in code on "who is doing this" compares with `ctx.actor`, the person the access rules judge; `ctx.subject` only says for whom | `a_tutor_changes_a_roster_only_with_each_right`; mutation `roster-right-of-the-signed-in-person` | - | enforced |
