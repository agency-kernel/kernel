# Lessons from kmob/push-firebase

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-25 | c-push-firebase part 4b: FCM cannot be asked what it sent and keeps no idempotency key, its access token outlives one push, and the service account key names its own `token_uri`. A sender that followed the key's address, kept a refused token, or tested a connection with a real push would leak a credential, fail every push for an hour, or wake a phone. | The Firebase service calls only its two declared hosts (never the key's `token_uri`), signs the assertion with the tenant's key, caches the access token under the SHA-256 of the whole key file (never the email and key id alone, which any file can repeat) and drops it on a 401 or 403, capped at one hour, an ended one leaving on the next insert, checks the project id before it goes in a path, deletes a device only on UNREGISTERED (SENDER_ID_MISMATCH and 404 are another project: refused, and the connection test fails), and counts a push whose answer was lost as sent (at most once). Its connection test is `validate_only` to a device no phone holds. | `crates/adapter-push-http/tests/firebase.rs` on a local stand-in that checks the RS256 signature; mutations kmob-fcm-gone, -project, -cache, -drop, -validate, -test-refused, -digest, -wrong-project, -lifetime, -prune | enforced |
