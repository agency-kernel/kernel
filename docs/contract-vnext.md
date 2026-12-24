# Contract vnext

Frozen by the merge queue from v143 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Sign-up code routes (f-self-signup). Both take the identity provider's token and `X-Tenant`, and are admitted
  like `POST /v1/sign-up` (client address and subject attempt windows).
  - `POST /v1/sign-up/code` with `{ "channel": "email" | "sms", "address" }` answers `{}`. The code goes out once to
    that address on the channel's adapter where the environment allows it (capture otherwise), and never through
    the outbox. The pack declares the template `message.identity.code` with the one variable `code: text`, checked at
    load.
  - `POST /v1/sign-up/code/check` with `{ "channel", "address", "code" }` answers `{ "proof" }`: a one-use proof of
    the address for that sign-in.

## Who must follow

Nobody: the code routes are new; nothing existing changes. A client that offers sign-up by code posts the first
route, then the second, and sends the proof with the request (part 7).
