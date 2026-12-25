# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- SMS over a tenant's connection (c-sms-twilio part 1):
  - A production tenant's SMS go to its `sms` connection; with none, a message is refused (`sms.not_connected`) instead
    of kept for the test API. Other environments are as before. The only provider is `sms-simulator`.
  - New config keys `sms.country_code`, `sms.allowed_prefixes` (none: no SMS leaves), `sms.text_max` and
    `sms.simulator_key` (secret).
  - `sms.country_code` is digits without a `+`; each `sms.allowed_prefixes` value starts with `+`. New formats
    `calling_code` and `phone_prefix`, and a registry key's `format` also holds for each value of a `text_list`.
  - A sign-up code follows the channel's connection too: over one in `testing` it reaches a test recipient only, over
    one that is `off` nobody (409 `connection.not_on`).
  - New delivery reason codes `sms.not_connected`, `sms.connection_changed`, `sms.number_invalid`,
    `sms.number_not_allowed`, `sms.no_text`, `sms.text_too_long`, `sms.refused`, `sms.unavailable`.
  - An SMS shows a date as the text `message.format.date` says (a pack may change it).

## Who must follow

A pack that sends SMS in production: without an `sms` connection its messages are now refused, not kept.
