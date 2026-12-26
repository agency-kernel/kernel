# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Learning content (ADR 043, c-learning-content):
  - `GET /v1/individuals/{id}/learning-content` (Cedar `view`) gives `{url, expires_at}`: a link to the page of the
    person's class, for the roles in `content.roles`. Never cached. `.../learning-content/offered` gives
    `{offered: true}` or the same refusal, without making a link.
  - `kernel-api` gains the module `content`: `Reader`, `ContentLink` and the port `LearningContent` (`link`, `offered`). Not a module
    capability.
  - `manifest` gains `Manifest::content` (`content.yaml`: `ContentFile`) and `KeyDecl::shared_names`.
  - New config keys `content.roles`, `content.pages`, `content.link_seconds`, `content.simulator_key`, and the provider
    `content-simulator`. New refusal codes `content.not_allowed` (403), `content.no_class`, `content.no_page`,
    `content.not_connected`, `content.page_refused` (409), `content.unavailable` (503) and `content.link_expired` (410).

## Who must follow

Nobody has to.
