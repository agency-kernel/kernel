# Contract vnext

Frozen by the merge queue from v338 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `notify` of a step: `also`, the channels it goes out on beside `channel` (a list, none by default).
- Setting `messaging.channels`: the agency's value for a channel may be a list, `{ template: { in_app: [in_app, email] } }`;
  `[]` is none in place of that channel. A plain value means what it meant.
- Reason `messaging.no_channel` (422, `template`): the value would leave a message on no channel.
- `GET /v1/config/messages`, each template: `goes_on`, every channel of the agency for each of the pack's. `sent_on`
  stays, the first of them: null for a channel the agency set to `[]`.


## Who must follow

A console that edits `messaging.channels` reads a list as well as a plain value, and shows `goes_on`. A pack changes
nothing.
