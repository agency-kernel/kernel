# Lessons from kmob/deploy-refresh

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-33 | k-deploy-refresh part 1: the apps had no way to learn that the platform no longer serves their version; only a tenant's own `min_version` in the screens' build refused an old app. One key per platform (`..._web`) is refused by H10 (a key never names a target value), and a `pairs` key could not check the shape of its values. | The oldest app version is the platform's alone: one `client.min_version` key of `platform=MAJOR.MINOR.PATCH` pairs (`version` format, each platform once, platform scope only), read by the apps from `GET /v1/me/client` under the caller's own `Prefs` view; a platform not named takes every version. A `pairs` key may declare a `format`, which its values must match; it still offers its `allowed` choices (only `role:id` entries offer none), and the route answers every declared platform. | `an_oldest_app_version_is_three_numbers_and_the_platforms_alone` (manifest), `the_oldest_app_version_is_set_for_the_platform_only` (kernel), `the_oldest_app_versions_are_the_platforms_and_never_read_for_someone` (server); mutations kmob-version-format, -pair-format, -platform-only, -each-platform, -own-only, -offered | Active |
