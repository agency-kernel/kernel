# Contract vnext

Frozen by the merge queue from v195 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Setting type `message_channels`; the settings `messaging.channels` (tenant, default `{}`) and
  `messaging.sender_name` (platform and tenant, default empty; format `short_line`). Core format `short_line`: one
  plain line of 1 to 60 characters. `Message.sender_name`. Reason
  `messaging.channel_unknown` (422). `GET /v1/config/messages` also gives `sender_name` and each template's `sent_on`.
- `text` on each item of `GET /v1/inbox` and its marks: the agency's own words, or null. A client shows it in place of the template.

## Who must follow

- No pack has to change: an agency that sets nothing sends as before.
