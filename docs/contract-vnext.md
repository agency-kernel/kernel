# Contract vnext

Frozen by the merge queue from v111 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

Added: `GET /v1/languages` (action `view` on the new kernel entity `Languages`). It answers `{offered, default}`: the
languages the caller's agency offers in its apps (`tenant.languages`, empty for no choice) and the one they open in
(`tenant.default_language`, or the first offered one when the default is not offered). Every member of the agency
reads it (tutoring pack permit `members-read-languages`). Nothing else changed.

## Who must follow

Nobody has to: the route is new. The web and mobile apps read it in f-app-language part 3, to show a language choice.
A pack that wants its members to read it adds a `view` permit on `Languages`; without one the route answers 403.
