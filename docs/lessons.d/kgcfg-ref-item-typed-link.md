# Findings: a reference item's typed link to an item of another kind (lane KG-CFG, G101)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rilink-1 | The activities configuration page needs each activity's type, an item of another kind in the same taxonomy; `parent_id` is same-kind by rule, so the type had nowhere to go, and a free link could name a subject, another activity or an archived type | A cross-kind link is a field of its own (`link_id`), with the target kind declared per source kind in a record rule (`ref_item.link_kind`; a kind that declares none takes no link) and a live target required on every write of the link (`ref_item.link_archived`); a link made before its target's archive stays, label included | `server/tests/ref_item_link.rs` `a_link_goes_only_to_the_declared_kind`, `a_link_names_a_live_item_of_this_agency`, `an_activity_is_listed_and_filtered_by_its_type`; mutations `ref-item-link-kind`, `ref-item-link-archived` | 015 | enforced |
