# Contract vnext

Frozen by the merge queue from v91 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

One route added: `GET /v1/screens/{entity}/live` (action `view` on the entity, ADR 030 decision 11), the
tenant's live screen changes for the pages of that entity, as the caller may see them. Nothing existing changes.

## Who must follow

Nobody has to: it is an addition. The web, phone web and native apps read it (k-overlay-in-apps).
