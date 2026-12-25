# Contract vnext

Frozen by the merge queue from v184 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- A connection's health (ADR 037 decision 3, c-connection-routes):
  - `POST /v1/settings/connections/{kind}/test` (`edit` on `Settings`, a tenant-wide admin) gives
    `{ connection, failure }`: the connection after the test, and the code of what failed or `null`.
  - `POST /v1/settings/connections/{kind}/clear-failure` (the same) gives the connection, its state unchanged.
  - `GET /v1/settings/connections/{kind}/deliveries` (`view` on `Settings`) gives `{ items, more }`: `id`, `entity`,
    `record_id`, `template`, `state`, `attempts`, `reason`, `created_at`, `sent_at`.
  - New refusal codes (409) `connection.none_chosen`, `connection.switched_off`, `connection.no_test`,
    `connection.missing_secret`, `connection.no_log`; `connection.changed` when it changed during the test.
  - Declared, with labels: `connection.key_refused` and `connection.no_answer`, what an adapter says of a connection.
  - New config key `connections.log_max` (platform and pack; default 50, 1 to 500).
  - `kernel-api` gains `connections::ConnectionTester`, `connections::Tested` and `secrets::OpenedSecrets`.

## Who must follow

- The console's connections page may offer the three. Nobody has to change.
