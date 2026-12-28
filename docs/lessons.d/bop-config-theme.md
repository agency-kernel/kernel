# Findings: bo-config-theme

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bop-theme-1 | Only the UI compiler knew which colours leave a text readable; a value set over the API never passes it | What a page checks before publishing is checked by the server too, and both run the same cases | manifest `theme` the_server_and_the_ui_compiler_agree_on_what_is_readable, unit `theme-cases.test.ts`; mutations bop-theme-readable-in-every-scheme, -readable-in-every-size, -clear-ground-shows-through, -checked-when-set | 012 | enforced |
| bop-theme-2 | A theme value ends up in a stylesheet | An agency's colour is `#rrggbb` and nothing else, for a name of the palette | manifest `theme` only_plain_colours_of_the_palette_are_taken; mutations bop-theme-plain-colours-only, -known-names-only | 012 | enforced |
| bop-theme-3 | A struct read from JSON also takes a list, its members in order | A value that must be an object is asked to be one before it is read into a type | the same test | 012 | enforced |
| bop-theme-4 | The first tests tried bad colours only for every scheme, through one route, with a colour another check guards too | A rule on a value is tested in each place the value can stand, by each route that writes it, with a value no other rule refuses | manifest `theme` only_plain_colours_of_the_palette_are_taken, server `config_theme`; mutations bop-theme-one-scheme-asked-too, -checked-one-at-a-time, -over-the-packs-look | 012 | enforced |
| bop-theme-5 | A value checked against the pack can turn invalid with a new pack version | A setting whose check reads the pack has its arm in the upgrade's dry run | kernel `tests::pack_upgrade` colours_too_faint_over_the_candidates_look_are_reported; mutation bop-theme-upgrade-asks | 012 | enforced |
| bop-theme-6 | The case "just under the least contrast" stood 0.2 below it, so a rule 0.2 too weak passed | A limit is tested with the nearest value on each side of it | the shared cases "just over" and "just under the least contrast", and their number; mutation bop-theme-least-contrast-exact | 012 | enforced |
