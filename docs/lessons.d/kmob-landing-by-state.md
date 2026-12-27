# Lessons from kmob/landing-by-state

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-28 | k-landing-by-state part 1 (G-TRI-AUTH-2): the landing page followed the roles only, compiled per role set. A member whose onboarding was not done landed on the same page as an active one, and nothing told an app their state. | `GET /v1/me/landing` answers the caller's own `{state, page}`, under their own `Prefs` view (never while acting for someone). The state is their own dossier status: the one journey subject record naming them, read in their own view. Two records or none, or no journey, is `member`, and so is a tenant with the onboarding module off. The page is the first `role:state=page` pair of `identity.landing_by_state` for one of their roles (`*` for any) and that state. Each pair is checked when written (format `landing_pair`: a page id, never an address), and no journey may name a status `member`. No pair keeps the app's own home. | server `tests/onboarding.rs::a_member_lands_by_their_role_and_their_dossier_status` and `with_the_onboarding_module_off_everyone_is_a_member`, `landing::tests`, manifest `a_landing_pair_names_a_page_and_no_status_is_member`; mutations kmob-landing-one-record, -status, -role, -star, -state, -empty-page, -own-only, -module-off, -format, -no-member-status | enforced |
