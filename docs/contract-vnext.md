# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- An agency's paid month (c-sms-twilio): new config key `sms.monthly_max` (platform and tenant, a tenant may only lower
  it) and new delivery reason code `messaging.monthly_limit` (409, `channel`, `limit`): the SMS is refused, not kept.

- It holds for sign-up codes by SMS too: `messaging.monthly_limit` is a new answer where a code is asked for.
- `sms.text_max` is a ceiling now: a tenant or a pack may only shorten the platform's.

## Who must follow

Nobody has to.
