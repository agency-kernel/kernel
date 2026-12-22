# Contract vnext

Frozen by the merge queue from v91 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

`Blueprint` gains an optional `video: VideoDecl { screen_share: [role] }`: the participant roles whose holders may share a
screen in the record's video room (validated against `participants`). The join answer's LiveKit `room` gains
`screen_share` (bool), and the join token's `canPublishSources` is camera and microphone, plus the screen for those roles.

The pack reasons gain `occurrence.extend_not_yet`, `occurrence.extend_too_late` and `occurrence.extend_too_long` (409, param `command`), the refusals of
the tutoring pack's new `add_time` command on a session under way.

## Who must follow

No one: the key is optional, and a blueprint without it shares no screen. Packs that want a screen-sharing animator
add `video: { screen_share: [<role>] }` (the tutoring pack: `provider`).
