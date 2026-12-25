//! People's names in messages (`names` of a step): the labels of the message's own record that hold a person's display,
//! read as the person who gets the message. The app's record screen reads them through the same [`Kernel::s_detail`], so
//! no message tells more than that screen does.
//!
//! - They are read when the message is sent and when an inbox shows it, never stored with the delivery: a correction, an
//!   erasure or a lost right is followed.
//! - A setting of the agency (`settings`: its help address) is read at the same two moments.
//! - A name the reader may not see, or that nobody has, is said with the pack's word: never an empty gap.
use std::collections::BTreeMap;

use kernel_api::{ActorId, RecordId, RequestCtx, TenantId, Value};
use manifest::Manifest;
use manifest::i18n::canonical_tag;
use serde_json::Value as J;
use uuid::Uuid;

use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError, Session};

/// Each variable, and the label of the step's record it shows.
pub(crate) type Names = BTreeMap<String, String>;

/// The pack's word for a person not named, in each language it has.
#[derive(Debug, Clone, Default)]
pub(crate) struct Unnamed {
    by_language: BTreeMap<String, String>,
    default: String,
}

impl Unnamed {
    pub(crate) fn from_manifest(m: &Manifest) -> Self {
        let word = |l| {
            let p = m.messaging.person_names.as_ref()?;
            m.label_in(&p.unknown, l).map(String::from)
        };
        Self {
            by_language: (m.languages().into_iter())
                .filter_map(|l| Some((l.to_string(), word(Some(l))?)))
                .collect(),
            default: word(None).unwrap_or_default(),
        }
    }

    fn word(&self, locale: Option<&str>) -> &str {
        let mut tag = locale.and_then(canonical_tag);
        while let Some(t) = tag {
            if let Some(w) = self.by_language.get(&t) {
                return w;
            }
            tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
        }
        &self.default
    }
}

impl Kernel {
    /// Puts the names of a step on `params`, for its record `id` of `table`, as `ctx`'s person reads them.
    pub(crate) async fn put_names(
        &self,
        s: Option<&Session>,
        ctx: &RequestCtx,
        (table, id): (&str, Uuid),
        names: &Names,
        locale: Option<&str>,
        params: &mut J,
    ) -> Result<(), KernelError> {
        let read = match s {
            Some(s) => self.s_detail(s, ctx, table, RecordId(id), false).await,
            None => Err(KernelError::Forbidden),
        };
        let rec = match read {
            Ok(rec) => rec,
            // Nothing of the record is theirs to read (or its module is off): nobody is named.
            Err(KernelError::NotFound | KernelError::Forbidden | KernelError::Refused(_)) => {
                Default::default()
            }
            Err(e) => return Err(e),
        };
        for (var, label) in names {
            let name = match rec.get(label) {
                Some(Value::Text(v)) if !v.trim().is_empty() => v.trim(),
                _ => match &self.config {
                    Some(c) => c.messaging.unnamed.word(locale),
                    None => "",
                },
            };
            params[var] = name.into();
        }
        Ok(())
    }

    /// Puts the agency's settings a step shows on `params`; the first one that is empty, if any.
    pub(crate) async fn put_settings(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        settings: &BTreeMap<String, String>,
        params: &mut J,
    ) -> Result<Option<String>, KernelError> {
        let mut empty = None;
        for (var, key) in settings {
            let v = self.setting_in_str(tx, tenant, key).await?;
            let line = v.as_str().unwrap_or_default().trim();
            if line.is_empty() {
                empty.get_or_insert_with(|| key.clone());
            }
            params[var] = line.into();
        }
        Ok(empty)
    }

    /// [`Kernel::put_names`] for a message about to be sent to `person`, under their own live access. Someone with no
    /// membership reads nothing, nor does someone whose access is closed (k-access-end).
    pub(crate) async fn put_names_for(
        &self,
        (tenant, person): (TenantId, Uuid),
        of: (&str, Uuid),
        names: &Names,
        locale: Option<&str>,
        params: &mut J,
    ) -> Result<(), KernelError> {
        let ctx = RequestCtx::user(tenant, ActorId(person));
        let s = match self.open(&ctx, false).await {
            Err(KernelError::Forbidden) => {
                return self.put_names(None, &ctx, of, names, locale, params).await;
            }
            Err(KernelError::Refused(r)) if r.code == crate::principal::ACCESS_CLOSED => {
                return self.put_names(None, &ctx, of, names, locale, params).await;
            }
            s => s?,
        };
        let r = self
            .put_names(Some(&s), &ctx, of, names, locale, params)
            .await;
        self.finish(s, r).await
    }
}
