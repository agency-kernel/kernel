# 045. Push notifications: a device registers itself for its signed-in person, Firebase as the provider

- **Status:** proposed
- **Date:** 2026-12-25

## Context

The connector plan of 22 Dec asks for push notifications to the installable app and to browsers, with Firebase as the
provider (row c-push-firebase), built and tested on a simulator: no account, no platform key and no real send before
the owner says so. ADR 037 gives the `push` kind, its connection states and the test-recipients rule. Two things are
missing. A push address (a device token) is not typed in by an admin like an email address: the app gets it from the
phone or the browser and must hand it to the server. And a person has several devices, while a message today has one
address. This is tier 1 (messaging, identity): a token on the wrong person sends a child's message to someone else.

## Decision

1. **A device registers itself, for the person signed in on it.** `PUT /v1/me/devices/{device}` with the token and the
   platform (`ios`, `android`, `web`); `DELETE /v1/me/devices/{device}`; `GET /v1/me/devices` lists the caller's own
   devices (platform and when last seen), never a token. `{device}` is a random UUID (version 4, 122 random
   bits) the app makes once per install: nobody guesses another person's, and `GET` lists the caller's own only.
   - The person is the session's party, never a field of the request: nobody registers a device for someone else.
     Only a person signed in for themself uses these routes; every other session is refused (`forbidden`):
     - a session acting for a subject (a delegation): the device would be registered under the wrong name;
     - a support session (ADR 029) never reaches these routes: it reads a tenant only through the support list and
       get, never through `/v1/me`;
     - a timer, a webhook or a flow: no device is theirs.
     ADR 004's profile session (a child opened on a parent's device) and guest do not exist in the code yet. When they
     do, they are refused the same way: the device is the parent's, and a child's messages already reach the guardian.
   - A request that names a person, or any field beyond the token and the platform, is refused (422
     `field.wrong_type`), not ignored.
   - The order of answers: the session first (a caller not signed in hears 401 whatever the path and the body carry),
     then who may ask (`forbidden`), then push off, then the request itself (a malformed device id or body is 422).
   - **Push off.** Push is off when the pack declares no `push` channel: all three routes answer `push.not_enabled`
     and nothing is kept. Whether a message goes out is the tenant's push connection (ADR 037), not this switch: a
     device registers before its agency connects a provider, and is sent to once one is connected.
   - The device id is the contact point's id. An id already held on another channel (an email or a phone point) is
     refused (`push.device_taken`), the same for one's own and anyone's, and that point is never rewritten. The app
     makes a new id.
   - The device is a contact point of channel `push` (`contact_points`, forced RLS). `verified` is true: the session
     proves that the device belongs to the person. Its purposes are every purpose the pack's messaging declares: what a
     person no longer wants is an opt-out, as on any other contact point.
   - **One token, one person.** Registering a token, or a device id, that another person of the tenant holds moves it:
     the other person's row is deleted in the same transaction. On a shared phone, the last person signed in gets the
     messages, never the one before. Signing out in the app deletes the device. The app sends its token again at each
     start, so a token the phone has changed replaces the old one.
   - **This holds within one tenant.** Row-level security keeps tenants apart, so a registration in tenant B does not
     see or move the same token held in tenant A. The app therefore deletes its device before it signs in to another
     agency, as at sign-out; it holds one agency's session at a time. A phone that crashed between the two keeps its
     registration in A, for the person who last signed in there: A's messages for that person still reach the phone,
     never another person's. A platform index of tokens across tenants is the fix if agencies share phones, a later row.
   - At most `messaging.push_max_devices` devices per person (default 10, min 1, max 50). A registration beyond it
     removes the device seen least recently.
2. **A message goes to the most recently seen device.** The dispatcher already picks one address per message, preferred
   first. For `push`, the preferred point is the device that registered or refreshed last. One device per message keeps
   the outbox rule (one row per step, recipient and channel) and its replay guarantee unchanged. Fan-out to every device
   is a later row, if agencies ask for it.
3. **Two providers of kind `push`.** `push-simulator` (no network, for tests and demos) and `firebase` (Firebase Cloud
   Messaging HTTP v1). The Firebase declaration:
   - setting `project_id`, `routes_credential`;
   - secret `push.firebase.service_account` (the service account key, ADR 034), used only to get a short access token;
   - hosts `oauth2.googleapis.com` and `fcm.googleapis.com`, nothing else (ADR 037 decision 5).
   It is built and tested against a local stand-in for those two hosts. No real Firebase project is used until the owner
   creates one.
4. **A token the provider rejects is removed.** When the provider says the token is no longer registered, the delivery
   settles `refused` with `push.device_gone` and that device's contact point is deleted. The delivery is not tried on
   the person's next device: it is one outbox row, and it settles there. The next message goes to the next device. It
   is a fault of the device, not of the connection: the connection does not become `failing`.
5. **What leaves.** The push carries a title, the text and the delivery id, nothing else and no record data. The
   text is the variant the dispatcher chose, in the reader's language, or the agency's own wording. Templates have no
   title of their own, and their names (`message_name.*`) are staff wording ("Tutor late (to the tutor)"), so the
   title is the agency's sender name; without one it is empty and the phone shows the app's name. The lock screen shows the text, so packs keep push texts short and free of
   pupil details. The tenant chooses to turn the connection on, knowing the text passes through the provider.
6. **A device does not outlive the membership.** A device is used only while its person holds a live membership of the
   tenant: the dispatcher skips a `push` point whose party has none. A membership can end at a set time with no
   command, so this check at send is the wall. Ending the last membership now also deletes the person's devices.
   The erase row will delete every contact point of a person, devices included.

7. **The app's side** (k-push-register, `runtime/src/push-device.ts`, web and phone). The app registers at each start and
   when the token changes. The token comes from a push service its shell puts in place; until the platform has a push
   project no app has one, and nothing is read or sent. Asking the person to allow notifications belongs to that
   service. At sign-out the app removes the device and also gives the token back to the platform. Without network both
   can fail: the token then lives, and a message for who left may still show, until the app starts again with network.
   The device keeps a mark for that. Every start, also with nobody signed in, first gives the marked token back, and
   nobody is registered before that worked. The same holds when the device was last registered for another person or
   agency: this closes the crashed-phone case of decision 1.

## Alternatives

- **The app sends the token in a profile field.** Rejected: any form that edits a person could set someone else's
  token, and the device list would not exist.
- **Send to every device at once.** One outbox row per device changes the replay key, and a person who opens the app
  on one device would still be pushed on the others. It is left for a later row.
- **Firebase topics per person.** Topic subscription needs a second API and deletes slowly. Rejected.
- **A provider per platform (APNs, web push).** Firebase already delivers to iPhone, Android and browsers, behind
  one key. Another provider can be added later behind the same kind.

## Consequences

- The installable app (row f-phone-app) asks for permission, gets its token, and calls the device routes after
  sign-in and at each start. It deletes the device at sign-out.
- A person signed in on two phones gets each push on the phone they used last.
- Until the owner creates a Firebase project, push works only with `push-simulator`.

## Enforcement

Tier 1. Each wall has a test and a mutation entry:
- a registration is always for the session's party: a person id in the request is refused;
- the session is judged before the path and the body (401 first);
- with no push channel declared, every route answers `push.not_enabled`;
- a device id held on another channel is refused, and that point is not rewritten;
- a session acting for someone and a system cause are refused;
- a token or a device id held by another person is moved, never shared;
- no route returns a token;
- the device limit removes the least recently seen device;
- a device whose person has no live membership is not sent to;
- a rejected token removes its device and does not make the connection `failing`;
- the Firebase adapter (`crates/adapter-push-http`) calls only its two declared hosts, never the key's own `token_uri`,
  and is tested on a local stand-in that checks the signed assertion: each FCM error, the token cache, the project id
  and the connection test (`validate_only`, to a device no phone holds; another project fails it). Only `UNREGISTERED`
  deletes a device. FCM keeps no idempotency key: a push whose answer was lost counts as sent, and a 5xx is tried
  again, so a push Google took all the same can show twice. The shared conformance crate of ADR 037 does
  not exist yet; the gate's walls are tested in `crates/adapter-channels/src/push/tests.rs`. Firebase is declared,
  not yet offered: the server wires the simulator only, until the owner creates a project.
