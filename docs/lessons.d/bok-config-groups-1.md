# Lessons of bok/config-groups-1 (row k-config-groups part 1a: schema, ADR 011 amendment of 26 Dec)

| id | Lesson | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| cg1-1 | A key that could vary by site through the unit level and through groups of sites would need a precedence between the two that nobody asked for | A key of the unit scope never lists `org_unit` in `targets:`; `safety:` is for `int` keys only. Both refused at load | manifest test a_safety_key_is_an_int_and_a_unit_key_takes_no_groups_of_sites | 011 | open |
