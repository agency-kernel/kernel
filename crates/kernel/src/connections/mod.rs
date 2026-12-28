//! Provider connections (ADR 037): a tenant's chosen provider per kind in the kernel table `tenant_connections`,
//! written only through the settings door, read by adapters through `kernel_api::connections::Connections`. The
//! providers are declared by their adapters and registered at start-up ([`crate::Kernel::with_providers`]).
mod log;
mod store;
mod templates;
mod test;

pub use kernel_api::connections::{
    Connection, ConnectionState, ConnectionTester, Outcome, ProviderDecl, SettingDecl, SettingType,
    SettingValue, TemplateNames,
};
pub use log::{LogPage, LoggedMessage};
pub(crate) use store::Gate;
pub use store::{ConnectionPut, ConnectionView};
pub use templates::{MissingTemplate, TemplatesLeft};
pub use test::ConnectionTest;

use std::collections::{BTreeMap, BTreeSet};

use kernel_api::Reason;
use manifest::{ConnectionKind, KeyDecl, Scope};

/// The providers of a deployment, checked against the pack: a declared kind each, one kind per provider id (a
/// provider's secrets serve one connection, ADR 037 decision 1), secrets that are tenant secret keys, and
/// settings that are not.
/// Serialises every write of a tenant's connections and their secrets (`$1` the tenant) until commit: a PUT, a
/// secret set or deleted, a report. READ COMMITTED alone lets two of them read the same version and both write
/// after it (rev7 #70); a row lock misses the create, which has no row yet. Taken first, before any read.
pub(crate) const CONNECTIONS_LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/connections', 0))";

/// Fixed statements of the connection store (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![CONNECTIONS_LOCK]
}

/// Takes [`CONNECTIONS_LOCK`] for the transaction's tenant.
pub(crate) async fn lock(
    tx: &crate::db::tx::TenantTx,
    tenant: kernel_api::TenantId,
) -> Result<(), crate::KernelError> {
    let b = crate::query::Binder::new(tenant);
    tx.query(&b.finish(CONNECTIONS_LOCK.to_string())).await?;
    Ok(())
}

/// The words of each confirmation, by setting name, then language.
pub(crate) type ConfirmTexts = BTreeMap<String, BTreeMap<String, String>>;

/// The labels `connection.confirm.<setting>` that every language of the manifest has: nobody confirms words they
/// cannot read, so one that a language lacks counts as unwritten and its provider is refused at start.
pub(crate) fn confirm_texts(m: &manifest::Manifest) -> ConfirmTexts {
    let mut out: ConfirmTexts = BTreeMap::new();
    for lang in m.languages() {
        let labels = m.translations.get(lang).unwrap_or(&m.labels);
        for (key, text) in labels {
            if let Some(setting) = key.strip_prefix("connection.confirm.") {
                out.entry(setting.to_string())
                    .or_default()
                    .insert(lang.to_string(), text.clone());
            }
        }
    }
    out.retain(|_, texts| texts.len() == m.languages().len());
    out
}

pub(crate) fn check_providers(
    kinds: &[ConnectionKind],
    registry: &[KeyDecl],
    confirm: &ConfirmTexts,
    ps: &[ProviderDecl],
) -> Result<(), Reason> {
    let refuse = |p: &ProviderDecl, why: &str| {
        Reason::new("connection.bad_provider")
            .with("provider", p.id)
            .with("why", why)
    };
    let mut ids = BTreeSet::new();
    // A secret serves one provider: moving another provider away would delete it (rev7 #70).
    let mut secrets = BTreeSet::new();
    for p in ps {
        if !kinds.iter().any(|k| k.id == p.kind) {
            return Err(refuse(p, "undeclared kind"));
        }
        if !ids.insert(p.id) {
            return Err(refuse(p, "declared twice (a provider has one kind)"));
        }
        for name in p.secrets {
            let ok = registry
                .iter()
                .any(|d| d.key == *name && d.secret && d.scopes.contains(&Scope::Tenant));
            if !ok {
                return Err(refuse(p, "a secret that is not a tenant secret key"));
            }
            if !secrets.insert(*name) {
                return Err(refuse(p, "a shared secret"));
            }
        }
        if let Some(t) = p.templates {
            let ok = registry
                .iter()
                .any(|d| d.key == t.key && d.pairs && d.scopes.contains(&Scope::Tenant));
            if !ok {
                return Err(refuse(p, "templates named in no tenant list of pairs"));
            }
        }
        let mut seen = BTreeSet::new();
        for s in p.settings {
            if !seen.insert(s.name) {
                return Err(refuse(p, "a setting declared twice"));
            }
            if registry.iter().any(|d| d.key == s.name && d.secret) {
                return Err(refuse(p, "a setting that is a secret key"));
            }
            if s.ty == SettingType::Confirmed && !confirm.contains_key(s.name) {
                return Err(refuse(p, "a confirmation without its words"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "connector.test.password";

    fn registry() -> Vec<KeyDecl> {
        let mut r = manifest::tutoring().registry.clone();
        let mut d = r
            .iter()
            .find(|d| d.key == "tenant.week_starts_on")
            .cloned()
            .unwrap();
        d.key = SECRET.into();
        d.secret = true;
        r.push(d);
        r
    }

    fn p(kind: &'static str, id: &'static str, secrets: &'static [&'static str]) -> ProviderDecl {
        ProviderDecl {
            kind,
            id,
            settings: &[],
            secrets,
            hosts: &[],
            templates: None,
        }
    }

    #[test]
    fn a_provider_has_one_declared_kind_and_reads_only_tenant_secret_keys() {
        let kinds = &manifest::tutoring().connection_kinds;
        let r = registry();
        let words = ConfirmTexts::from([("tracking".to_string(), BTreeMap::new())]);
        let why = |ps: &[ProviderDecl]| {
            check_providers(kinds, &r, &words, ps)
                .err()
                .map(|e| e.params["why"].clone())
        };
        assert_eq!(
            why(&[p("email", "a", &[SECRET]), p("video", "b", &[])]),
            None
        );
        assert_eq!(
            why(&[p("email", "a", &[]), p("sms", "a", &[])]),
            Some("declared twice (a provider has one kind)".into()),
            "A PROVIDER DECLARED FOR TWO KINDS WAS ACCEPTED"
        );
        assert_eq!(why(&[p("fax", "a", &[])]), Some("undeclared kind".into()));
        assert_eq!(
            why(&[p("email", "a", &[SECRET]), p("video", "b", &[SECRET])]),
            Some("a shared secret".into()),
            "TWO PROVIDERS SHARE ONE SECRET"
        );
        assert_eq!(
            why(&[p("email", "a", &["tenant.week_starts_on"])]),
            Some("a secret that is not a tenant secret key".into())
        );
        const S: &[SettingDecl] = &[SettingDecl {
            name: SECRET,
            ty: SettingType::Text,
            required: false,
            routes_credential: false,
            retest: false,
        }];
        let mut bad = p("email", "a", &[]);
        bad.settings = S;
        assert_eq!(why(&[bad]), Some("a setting that is a secret key".into()));
        const fn yes(name: &'static str) -> SettingDecl {
            SettingDecl {
                name,
                ty: SettingType::Confirmed,
                required: true,
                routes_credential: false,
                retest: false,
            }
        }
        let mut own = p("email", "a", &[]);
        own.templates = Some(TemplateNames {
            key: "email.provider_templates",
            numbered: true,
        });
        assert_eq!(why(&[own]), None);
        own.templates = Some(TemplateNames {
            key: "tenant.week_starts_on",
            numbered: true,
        });
        assert_eq!(
            why(&[own]),
            Some("templates named in no tenant list of pairs".into()),
            "TEMPLATES NAMED WHERE NO PAIR FITS"
        );
        let mut platforms = r.clone();
        for d in platforms.iter_mut().filter(|d| d.pairs) {
            d.scopes = vec![Scope::Platform];
        }
        own.templates = Some(TemplateNames {
            key: "email.provider_templates",
            numbered: true,
        });
        assert!(
            check_providers(kinds, &platforms, &words, &[own]).is_err(),
            "TEMPLATES NAMED WHERE NO AGENCY WRITES"
        );
        bad.settings = const { &[yes("tracking")] };
        assert_eq!(why(&[bad]), None);
        bad.settings = const { &[yes("unwritten")] };
        assert_eq!(
            why(&[bad]),
            Some("a confirmation without its words".into()),
            "A CONFIRMATION NOBODY CAN READ WAS ACCEPTED"
        );
    }
}
