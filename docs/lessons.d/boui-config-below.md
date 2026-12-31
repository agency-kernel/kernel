# Lessons of boui/config-below

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-67 | The two sign-up reminders were bounded each, never against each other (RULE-SES-036): an agency could send the second before the first | A registry key may declare `below: <key>`: two `int` keys of the same unit and scopes, none set by an org unit. The loader checks the defaults and the pack's values; the kernel checks every tenant write over the values it leaves, by either key, and a draft again at publish (`config.order`, naming both keys and values). It only refuses: a platform value stays the ceiling | manifest tests.rs `below_names_an_int_key_of_the_same_unit_and_the_defaults_keep_the_order`, kernel settings.rs `the_second_reminder_never_goes_before_the_first`, console settings-order.spec.ts; mutations `boui-below-*` |  | done |
