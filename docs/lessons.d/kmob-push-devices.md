# Lessons from kmob/push-devices

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-21 | c-push-firebase: a push token comes from the phone, not from an admin, and phones are shared. A token kept under the person who signed in first would send a child's or a client's messages to whoever uses the phone next. | A push device is registered by the person signed in on it, for themself only (never for someone they act for). One token and one device id belong to one person of the tenant: registering either moves it. The device seen last is the one a message goes to. A device serves its person only while they hold a live membership. No answer holds a token. | `crates/kernel/src/tests/push_devices.rs`; mutations `kmob-push-*` | enforced |
| kmob-22 | rev5 #296: axum runs a handler's extractors before its body, so `Path<Uuid>` and `Json<T>` placed before `ctx()` answer 400, 415 or 422 to a caller with a wrong token, or none, instead of 401. The operator-token wall sent only well-formed requests and missed it. `/v1/me/prefs` (prefs.rs) has the same order on main. | A route that checks the session reads its path ids and body after `ctx()`: it takes them as `String` and `Bytes`, then parses them. | server test `push_devices::a_caller_not_signed_in_hears_401_first` (malformed body, no content type, bad id; no token and a bad one) | rule; prefs.rs is not fixed in this branch |
