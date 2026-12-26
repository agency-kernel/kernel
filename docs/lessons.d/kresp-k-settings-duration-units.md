# Lessons of kresp/k-settings-duration-units

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-settings-duration-units-1 | A config key that is a duration said only `type: int`: its unit lived in its name (`..._minutes`), so no screen could show 10080 as 7 days (G-PCL-30) | A duration key declares `unit` (seconds, minutes, hours, days), on an `int` key only; a key named for a unit declares that one (refused at load: `config.unit_missing`, `config.unit_not_int`); the settings document serves it | manifest test `a_duration_key_declares_the_unit_its_name_says`, kernel test `tests::settings::a_duration_key_says_its_unit`; mutations `kresp-du-named-key-declares`, `kresp-du-served` |
| kresp-k-settings-duration-units-2 | settings@1 showed and took a duration as raw minutes (G-PCL-30) | A duration is shown in the largest unit it is a whole number of, in the locale's words, and entered as an amount and a unit (its own or a larger one); what is sent stays in the key's unit | unit `durations.test.ts`, e2e `settings.spec.ts` "G-PCL-30" at 375, 768 and 1440 px; mutations `kresp-du-widget`, `kresp-du-shown`, `kresp-du-largest-unit` |
