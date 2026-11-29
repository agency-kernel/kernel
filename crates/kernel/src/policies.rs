//! The tenant's policy set: read for a request, published by an admin.
use std::sync::Arc;

use kernel_api::{Dir, ListQuery, PortResult, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::{Kernel, KernelError, db, query, text_of};

impl Kernel {
    /// The policy set for this tenant: its latest published version, else the pack's.
    pub(crate) async fn engine(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<Arc<AccessEngine>, KernelError> {
        if self.directory.is_some() {
            return Ok(self.access.clone());
        }
        let t = self.internal("access_policies")?;
        let q = ListQuery::default().order("version", Dir::Desc).limit(1);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(self.access.clone());
        };
        let r = db::decode(t, row)?;
        let version = match r.get("version") {
            Some(Value::Int(v)) => *v,
            _ => return Err(KernelError::Db("policy version".into())),
        };
        if let Ok(c) = self.tenant_policies.read()
            && let Some((v, e)) = c.get(&tenant)
            && *v == version
        {
            return Ok(e.clone());
        }
        let src = text_of(&r, "source").unwrap_or_default();
        // A stored set that no longer compiles denies everything for this tenant (fail closed).
        let e = Arc::new(
            self.access
                .with_policies(&src)
                .map_err(|_| KernelError::Forbidden)?,
        );
        if let Ok(mut c) = self.tenant_policies.write() {
            c.insert(tenant, (version, e.clone()));
        }
        Ok(e)
    }

    /// Publishes a tenant's policy set (admin roles only). It must validate against the schema and translate for
    /// every role it names (ADR 004, publish-time check); the new version is live for the next request.
    pub async fn publish_policies(&self, ctx: &RequestCtx, source: &str) -> PortResult<i64> {
        Ok(self.k_publish_policies(ctx, source).await?)
    }

    pub(crate) async fn k_publish_policies(
        &self,
        ctx: &RequestCtx,
        source: &str,
    ) -> Result<i64, KernelError> {
        let s = self.open(ctx, true).await?;
        let r = async {
            // A policy set holds for the whole tenant: only an admin whose one membership manages every org unit
            // publishes it (a site's coordinator would otherwise rewrite access for every site).
            self.require_admin(&s)?;
            self.require_tenant_wide(&s, ctx).await?;
            // A person named by id in a policy gets access no membership, reach check or invitation sees. Judged on
            // the parsed policies: comments and strings cannot hide a literal there.
            if names_a_person(source)? {
                return Err(KernelError::Refused(
                    refused("access.policy_invalid")
                        .with("detail", "a policy names a person by id"),
                ));
            }
            let eng = self.access.with_policies(source).map_err(|e| {
                KernelError::Refused(refused("access.policy_invalid").with("detail", e.to_string()))
            })?;
            let mut probes = vec![PrincipalInfo::default()];
            for part in source.split("Role::\"").skip(1) {
                if let Some(role) = part.split('"').next() {
                    probes.push(PrincipalInfo {
                        roles: vec![role.to_string()],
                        scope: vec![Uuid::new_v4()],
                        children: vec![Uuid::new_v4()],
                    });
                }
            }
            eng.check_publishable(
                &self.catalog,
                &probes,
                self.clock.now(ctx.tenant).timestamp(),
            )
            .map_err(|e| {
                KernelError::Refused(
                    refused("access.policy_untranslatable").with("detail", e.to_string()),
                )
            })?;
            let t = self.internal("access_policies")?;
            let q = ListQuery::default().order("version", Dir::Desc).limit(1);
            let rows =
                s.tx.query(&query::select_list(
                    t,
                    ctx.tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            let version = match rows.first().map(|r| db::decode(t, r)).transpose()? {
                Some(r) => match r.get("version") {
                    Some(Value::Int(v)) => v + 1,
                    _ => 1,
                },
                None => 1,
            };
            let rec = Record::from([
                ("version".to_string(), Value::Int(version)),
                ("source".to_string(), Value::Text(source.to_string())),
            ]);
            s.tx.query(&query::insert(t, ctx.tenant, &rec)?.0).await?;
            Ok(version)
        }
        .await;
        self.finish(s, r).await
    }
}

/// Whether a policy source names a person by id: any entity reference of the person type (`User`, namespaced or
/// not) anywhere in a parsed policy or template (scope, conditions, sets, records). A source that does not parse is
/// `access.policy_invalid`.
fn names_a_person(source: &str) -> Result<bool, KernelError> {
    use std::str::FromStr;
    let invalid = |e: &dyn std::fmt::Display| {
        KernelError::Refused(refused("access.policy_invalid").with("detail", e.to_string()))
    };
    let set = cedar_policy::PolicySet::from_str(source).map_err(|e| invalid(&e))?;
    let mut found = false;
    for p in set.policies() {
        found |= person_ref(&p.to_json().map_err(|e| invalid(&e))?);
    }
    for t in set.templates() {
        found |= person_ref(&t.to_json().map_err(|e| invalid(&e))?);
    }
    Ok(found)
}

/// An entity reference (`{"type": .., "id": ..}`, bare or under `__entity`) of the person type, anywhere in `v`.
fn person_ref(v: &serde_json::Value) -> bool {
    use serde_json::Value as J;
    let person = crate::reach::PERSON_TYPE;
    match v {
        J::Object(m) => {
            let named = m.contains_key("id")
                && m.get("type")
                    .and_then(J::as_str)
                    .is_some_and(|t| t == person || t.ends_with(&format!("::{person}")));
            named || m.values().any(person_ref)
        }
        J::Array(a) => a.iter().any(person_ref),
        _ => false,
    }
}
