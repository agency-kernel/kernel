# Lessons from kmob/push-simulator

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-23 | c-push-firebase part 3: a provider refusal settled the row `dead`, whatever it said. A token the phone gave up would stay the preferred device, and every later push to that person would die on it. | A push refusal `push.device_gone` settles its row `refused`, and deletes that device (the person's point with that token) before it settles; the next message goes to the device seen last of the rest. The row is not tried on another device, and the connection does not become `failing`. | kernel test `push_devices::a_device_the_provider_gave_up_goes`; adapter-channels `the_simulator_refuses_a_token_the_phone_gave_up`; mutations kmob-push-gone-* and kmob-push-sim-gone | rule |
