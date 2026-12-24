# Contract vnext

Frozen by the merge queue from v145 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- The AI assistant (c-ai-port part 1):
  - `kernel-api` gains the module `assistant`: the port `Assistant` (`ask`, text only: no tools, no actions) with
    `AiRequest`, `AiMessage`, `Speaker` and `AiAnswer`; and the port `AiUsage` (`take`, `settle`) with `AiCall` and
    `AiUse`, for the adapter that calls a provider. Neither is a module capability yet.
  - `Connections` is implemented for `Arc<T>`, as the other ports are.
  - `manifest` gains `Manifest::ai_features` and the type `AiFeature` (`packs/core/ai-features.yaml`).
  - New config keys: `ai.features`, `ai.tokens_per_month`, `ai.answer_max_tokens`, `ai.request_max_bytes` and the
    secret `ai.simulator_key`. `GET /v1/settings/connections` now offers `ai-simulator` for the kind `ai`.
  - New refusal codes: `ai.unknown_feature`, `ai.no_question`, `ai.question_too_long` (422); `ai.switched_off`,
    `ai.not_connected`, `ai.consent_required`, `ai.monthly_limit`, `ai.question_refused` (409); `ai.unavailable` (503).

## Who must follow

Nobody today: every AI feature is off by default, and an agency has to connect a provider first.
