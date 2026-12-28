# Lessons from bo-tenant-settings (ADR 029)

| Rule | Check | Status |
|---|---|---|
| A list of what a form may send is tested against the write itself: every bound and choice it offers is taken, one step past a bound is refused, and what the write always refuses is not offered | `the_list_is_what_adding_a_tenant_takes`, `the_list_follows_the_platforms_values`; mutations `bop-first-settings-*` | test |
| A second way to write a setting passes every check the first one has, and against today's values: the platform's newest version, and settings linked by `member_of` | `a_tenant_is_added_within_the_bounds_that_hold_now`, `linked_settings_must_agree_when_a_tenant_is_added`; mutations `bop-tenant-created-*` | test |
| A test of a read never prepares the write it is meant to prove: a list read just before refreshed the server and hid that the write used old values | `a_tenant_is_added_within_the_bounds_that_hold_now` | test |
