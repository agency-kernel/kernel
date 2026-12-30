# Findings: ksrc/label-views

Same columns as [lessons.md](../lessons.md). Lane K-SRC.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ksrc-lv-1 | A view of a record could name the label of an internal reference and not the reference: the pack loaded, and the view's reader would have read what the reference holds. No pack did it. | A `self_view`, `guardian_view` or `contact_view` that shows the name of an internal reference shows the reference too, checked at load. | `manifest: a_person_view_shows_a_name_only_with_its_reference`; mutation `person-view-name-alone` | 004 | enforced |
| ksrc-lv-2 | The check that a setting of the format `name` refuses the words CEL keeps had no test. | A setting whose format is `name` refuses the words a field's name may not be. | `manifest: a_setting_refuses_the_words_a_name_may_not_be`; mutation `tenant-name-kept-setting` | 038 | enforced |
