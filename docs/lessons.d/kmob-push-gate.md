# Lessons from kmob/push-gate

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-24 | c-push-firebase part 4a: the push simulator was the `push` adapter itself, so no tenant connection decided where a push went, a deployment had one provider for every agency, and nothing carried a title. A provider per agency (Firebase) could not be added without a second path. | A channel with outside providers has one gate (`push::Gate`, as `sms::Gate`): it refuses outside production and without the tenant's connection, reads the connection again after the key, renders the pack's text with the agency's name as the title (never a template's staff name), and hands one `Push` to the provider the connection names; a lookup never lifts a failing connection. A gone device reaches the dispatcher as `push.device_gone` and says nothing of the connection. Providers are `Service`s, the simulator one of them. | `crates/adapter-channels/src/push/tests.rs`; kernel `a_device_the_provider_gave_up_goes` through the gate; server `tests/push.rs` through `AppState::dispatcher()`; mutations kmob-push-gate-production, -off, -reread, -gone-quiet, -title, -provider, -lookup, -address, -no-text, kmob-push-server-wired | enforced |
