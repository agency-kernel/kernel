//! A person's own preferences (k-user-prefs): the choices that follow them to every device they sign in on, such as
//! light or dark and list or cards. One row per person in the kernel table `user_prefs`.
//!
//! - Cedar decides who has preferences at all: `view` and `edit` on the kernel entity `Prefs`, owned by the caller
//!   (like `Inbox`), for a person signed in for themself (never while acting for someone). Only the owner reads and
//!   writes their row: every query is bound to the caller's actor (`query::select_prefs`),
//!   inside the caller's tenant transaction, so RLS keeps tenants apart underneath. Nobody else's row, of the same
//!   tenant or another, is ever read or changed; there is no id to name one.
//! - What is kept is declared: `prefs.kept` (platform and pack) names the keys. A stored key is a kept name, or a kept
//!   name, a dot and a suffix (`list_layout.<list>`: one list's choice). Values are texts; the whole set, keys included, is bounded by `prefs.max_bytes`.
//! - A write is a change: each named key is set, or removed with `null`; the others stay. A key no longer kept is
//!   neither served nor kept on the next write. The whole set is bounded by `prefs.max_bytes`.
//! - Filters are not preferences: saved views keep them (`crate::views`).
use kernel_api::{Cause, ConfigKey, PortResult, Reason, Record, RequestCtx, Value};
use serde_json::{Map, Value as J};

use crate::access::Residual;
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session, db, query};

/// The kernel table of the rows (one per person).
const TABLE: &str = "user_prefs";
/// The registry key naming the kept keys.
const KEPT: ConfigKey = ConfigKey("prefs.kept");

fn invalid(code: &str, key: &str) -> KernelError {
    KernelError::Invalid(Reason::new(code).with("key", key))
}

/// Whether `key` is kept: a kept name, or a kept name, a dot and a suffix of lower-case letters, digits, `_`, `-`
/// and `.` (its length is bounded with the whole set, by `prefs.max_bytes`).
fn is_kept(kept: &[String], key: &str) -> bool {
    kept.iter().any(|k| {
        key == k
            || key
                .strip_prefix(k.as_str())
                .and_then(|r| r.strip_prefix('.'))
                .is_some_and(|s| {
                    !s.is_empty()
                        && s.chars().all(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c)
                        })
                })
    })
}

/// The kept keys of a stored set: what is no longer kept, or is not a text, is dropped.
fn kept_only(kept: &[String], stored: &J) -> Map<String, J> {
    stored
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, v)| is_kept(kept, k) && v.is_string())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// A change applied to the kept set: each key kept, each value a text or `null` (removed); the result within
/// `max_bytes` (its JSON form).
fn apply(
    kept: &[String],
    mut set: Map<String, J>,
    change: &J,
    max_bytes: usize,
) -> Result<Map<String, J>, KernelError> {
    let o = change.as_object().ok_or_else(|| {
        KernelError::Invalid(Reason::new("field.wrong_type").with("field", "prefs"))
    })?;
    for (k, v) in o {
        if !is_kept(kept, k) {
            return Err(invalid("prefs.not_kept", k));
        }
        match v {
            J::Null => {
                set.remove(k);
            }
            J::String(_) => {
                set.insert(k.clone(), v.clone());
            }
            _ => return Err(invalid("prefs.bad_value", k)),
        }
    }
    let bytes = J::Object(set.clone()).to_string().len();
    if bytes > max_bytes {
        return Err(KernelError::Invalid(
            Reason::new("prefs.too_large").with("max", max_bytes as u64),
        ));
    }
    Ok(set)
}

impl Kernel {
    fn prefs_table(&self) -> Result<&Table, KernelError> {
        self.internal(TABLE)
    }

    /// The kept keys (`prefs.kept`).
    fn kept_prefs(&self) -> Result<Vec<String>, KernelError> {
        Ok(self
            .base_setting(KEPT.0)?
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The caller's own stored set (none: empty), locked for a write.
    async fn own_prefs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        lock: bool,
    ) -> Result<Option<(Record, J)>, KernelError> {
        let rows =
            s.tx.query(&query::select_prefs(t, ctx.tenant, ctx.actor.0, lock)?)
                .await?;
        let Some(row) = rows.first().map(|r| db::decode(t, r)).transpose()? else {
            return Ok(None);
        };
        let stored = match row.get("prefs") {
            Some(Value::Json(j)) => j.clone(),
            _ => J::Null,
        };
        Ok(Some((row, stored)))
    }

    /// Cedar `action` on the caller's own `Prefs`; else `Forbidden` (the session rolled back). A person signed in
    /// for themself only: nobody reads or changes preferences while acting for someone (neither the subject's nor
    /// their own under the subject's name), and no system cause has any.
    async fn prefs_session(&self, ctx: &RequestCtx, action: &str) -> Result<Session, KernelError> {
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Err(KernelError::Forbidden);
        }
        let now = self.clock.now(ctx.tenant).timestamp();
        let s = self.open(ctx, action == "edit").await?;
        if !s
            .engine
            .prefs_allowed(ctx.tenant, ctx.actor, &s.principal, action, now)
        {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        Ok(s)
    }

    /// The caller's own roles, under the check of their own preferences' read (Cedar `view` on their `Prefs`, the
    /// caller acting for themself): what their landing page follows (k-landing-by-state, `GET /v1/me/landing`).
    pub async fn own_roles(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<std::collections::BTreeSet<String>> {
        let s = self.prefs_session(ctx, "view").await?;
        let roles = s.principal.roles.iter().cloned().collect();
        Ok(self.finish(s, Ok::<_, KernelError>(roles)).await?)
    }

    /// The caller's own preferences: the kept keys only (Cedar `view` on their `Prefs`).
    pub async fn prefs(&self, ctx: &RequestCtx) -> PortResult<J> {
        let s = self.prefs_session(ctx, "view").await?;
        let r = async {
            let t = self.prefs_table()?;
            let kept = self.kept_prefs()?;
            let stored = self
                .own_prefs(&s, ctx, t, false)
                .await?
                .map(|(_, j)| j)
                .unwrap_or(J::Null);
            Ok(J::Object(kept_only(&kept, &stored)))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The wall of a reading of the caller's own app settings (k-offline-queue, `GET /v1/me/offline`): Cedar `view`
    /// on their own `Prefs`, never while acting for someone. Reads nothing.
    pub async fn own_view(&self, ctx: &RequestCtx) -> PortResult<()> {
        let s = self.prefs_session(ctx, "view").await?;
        Ok(self.finish(s, Ok::<_, KernelError>(())).await?)
    }

    /// Changes the caller's own preferences (each named key set, or removed with `null`) and answers the whole set
    /// (Cedar `edit` on their `Prefs`).
    /// The first write makes the row; two first writes at once make one (the owner's unique index), then the row is
    /// locked so concurrent changes apply one after the other.
    pub async fn set_prefs(&self, ctx: &RequestCtx, change: &J) -> PortResult<J> {
        let s = self.prefs_session(ctx, "edit").await?;
        let r = async {
            let t = self.prefs_table()?;
            let kept = self.kept_prefs()?;
            if self.own_prefs(&s, ctx, t, false).await?.is_none() {
                let rec = Record::from([
                    ("owner_id".to_string(), Value::Uuid(ctx.actor.0)),
                    ("prefs".to_string(), Value::Json(J::Object(Map::new()))),
                ]);
                let (q, _) = query::insert(t, ctx.tenant, &rec)?;
                s.tx.query(&query::ignoring_duplicates(q)).await?;
            }
            let (row, stored) = self
                .own_prefs(&s, ctx, t, true)
                .await?
                .ok_or(KernelError::Db(
                    "user_prefs: row missing after insert".into(),
                ))?;
            let set = apply(
                &kept,
                kept_only(&kept, &stored),
                change,
                self.limits.prefs_bytes,
            )?;
            let id = match row.get("id") {
                Some(Value::Uuid(u)) => *u,
                _ => return Err(KernelError::Db("user_prefs: row without id".into())),
            };
            let rec = Record::from([("prefs".to_string(), Value::Json(J::Object(set.clone())))]);
            s.tx.query(&query::update(t, ctx.tenant, id, &rec, &Residual::Always)?)
                .await?;
            Ok(J::Object(set))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kept() -> Vec<String> {
        vec!["scheme".into(), "list_layout".into()]
    }

    #[test]
    fn a_key_is_kept_by_name_or_name_and_suffix() {
        let k = kept();
        assert!(is_kept(&k, "scheme"));
        assert!(is_kept(&k, "list_layout.page.learners"));
        assert!(!is_kept(&k, "list_layout."), "an empty suffix");
        assert!(!is_kept(&k, "list_layoutx"), "a longer name is another key");
        assert!(!is_kept(&k, "list_layout.Page"), "upper case");
        assert!(!is_kept(&k, "density"), "not kept");
    }

    #[test]
    fn a_change_sets_removes_and_refuses() {
        let k = kept();
        let set = apply(
            &k,
            Map::new(),
            &json!({ "scheme": "dark", "list_layout.l": "cards" }),
            4096,
        )
        .unwrap();
        assert_eq!(
            J::Object(set.clone()),
            json!({ "scheme": "dark", "list_layout.l": "cards" })
        );
        let set = apply(&k, set, &json!({ "scheme": null }), 4096).unwrap();
        assert_eq!(J::Object(set.clone()), json!({ "list_layout.l": "cards" }));
        let e = apply(&k, set.clone(), &json!({ "filter": "x" }), 4096).unwrap_err();
        assert!(matches!(e, KernelError::Invalid(r) if r.code == "prefs.not_kept"));
        let e = apply(&k, set.clone(), &json!({ "scheme": 1 }), 4096).unwrap_err();
        assert!(matches!(e, KernelError::Invalid(r) if r.code == "prefs.bad_value"));
        let e = apply(&k, set.clone(), &json!({ "scheme": ["dark"] }), 4096).unwrap_err();
        assert!(matches!(e, KernelError::Invalid(r) if r.code == "prefs.bad_value"));
        let e = apply(&k, set, &json!({ "scheme": "x".repeat(200) }), 100).unwrap_err();
        assert!(matches!(e, KernelError::Invalid(r) if r.code == "prefs.too_large"));
    }

    #[test]
    fn a_key_no_longer_kept_is_not_served() {
        let stored = json!({ "scheme": "dark", "density": "compact", "list_layout.l": 3 });
        assert_eq!(
            J::Object(kept_only(&kept(), &stored)),
            json!({ "scheme": "dark" })
        );
    }
}
