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
   devices (platform, registered and last seen), never a token. `{device}` is a random id the app makes once per install.
   - The person is the session's party, never a field of the request: nobody registers a device for someone else.
     A profile session (a child opened on a parent's device, ADR 004) cannot register (`push.profile_session`): the
     device is the parent's, and a child's messages already reach the guardian.
   - The device is a contact point of channel `push` (`contact_points`, forced RLS). `verified` is true: the session
     proves that the device belongs to the person. Its purposes are every purpose the pack's messaging declares: what a
     person no longer wants is an opt-out, as on any other contact point.
   - **One token, one person.** Registering a token, or a device id, that another person of the tenant holds moves it:
     the other person's row is deleted in the same transaction. On a shared phone, the last person signed in gets the
     messages, never the one before. Signing out in the app deletes the device. The app sends its token again at each
     start, so a token the phone has changed replaces the old one.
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
   settles `refused` with `push.device_gone` and that device's contact point is deleted. It is a fault of the device,
   not of the connection: the connection does not become `failing`.
5. **What leaves.** The push carries the message's title and text from the template's `push` variant, and the
   delivery id. It carries no record data. The lock screen shows the text, so packs keep push texts short and free of
   pupil details. The tenant chooses to turn the connection on, knowing the text passes through the provider.
6. **A device does not outlive the membership.** A person's devices are deleted in the transaction that ends their last
   membership of the tenant. No code writes or deletes contact points today (only seeds do), so this row adds that
   deletion for devices. The erase row will delete every contact point of a person, devices included.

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
- a registration is always for the session's party: a person id in the request is ignored;
- a token or a device id held by another person is moved, never shared;
- no route returns a token;
- the device limit removes the least recently seen device;
- a profile session cannot register;
- a person's devices are gone once their last membership has ended;
- a rejected token removes its device and does not make the connection `failing`;
- the Firebase adapter calls only its two declared hosts and passes the conformance suite of ADR 037 with its stand-in.
