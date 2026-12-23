# Lessons from bok/secrets-store (c-secrets, ADR 034)

| Rule | Check | Status |
|---|---|---|
| A value the platform must never answer gets its own type with no `Serialize`, `Display` or `Clone` and a redacted `Debug`; a probe of inherent consts against a fallback trait proves the missing impls at test time. | `crates/server/tests/settings_secrets.rs::a_secret_value_cannot_be_serialized_printed_or_cloned` | test |
| Encrypted tenant data is bound to its tenant, name and version as AEAD associated data, so a copied or moved row fails closed instead of opening elsewhere; RLS alone does not stop a dump, a restore or a hand-made row. | `a_sealed_row_opens_only_for_its_tenant_and_name`, mutations `secrets-bound-to-tenant`, `secrets-bound-to-name` | test |
| A "never in clear" claim is tested on the database itself (the column decoded, the change log, the settings table), not only on the HTTP answers. | `W::in_clear` in `settings_secrets.rs`, mutation `secrets-log-marker` | test |
| When a new store takes over a kind of value, the old write path refuses it explicitly (`settings.secret_key`); a test that wrote through the old path is changed to seed the legacy row directly, so the old wall (never answered) keeps its test. | `settings_explain.rs::explain_never_answers_a_secret_value`, mutation `settings-refuses-secret-keys` | test |
| Only adapters open a tenant secret, and a `SecretValue` stays out of contract, module and edge types. | fitness `secrets.rs` (rule ADR034) | fitness |
