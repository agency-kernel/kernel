# Lessons from boui/console-activity

| # | Rule | Check | Status |
|---|---|---|---|
| boui-41 | A test of "a late answer is dropped" checks which answer is shown, not how many rows: the late answer had one row too, so counting rows passed with the guard removed. | `activity.spec.ts` "one agency or the platform only": with the guard removed it fails since it names the row. Each async path needs its own: the older-page guard had none until review ("an older page asked before the choice changed is dropped") | new |
| boui-42 | A fixture holds only what the server can send today: an action name from a route still in review (one was written in, then taken out) is the invented data the console must not show. A value the console has no words for is tested with a mocked answer in the product build instead. | `fixtures/platform-audit.json` uses `tenant.set_status`, `settings.set`, `tenant.create`, all written by code on main, each with the object, from/to and generated reason the code writes (`"tenant"`, `Changed: <keys>`) | new |
