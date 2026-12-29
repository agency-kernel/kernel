//! The tenant's policy set: read for a request, published by an admin.
use std::sync::Arc;

use kernel_api::{Dir, ListQuery, PortResult, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::policy_overlay::{self, Grant};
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
        let Some(r) = self.live_policies(tx, tenant).await? else {
            return Ok(self.access.clone());
        };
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
        // A stored set that no longer compiles denies everything for this tenant (fail closed). An overlay (`add`) is
        // compiled again on this pack and added to its set; a union that fails keeps the overlay stored, never drops
        // it (that would lose its forbids), and its repair is published on the pack's set alone (`open_on_pack`).
        let e = match policy_overlay::stored(&r).map_err(|_| KernelError::Forbidden)? {
            Some(g) => policy_overlay::compile(&g, &self.access, &self.catalog, &self.people()?)
                .ok()
                .and_then(|src| self.access.with_overlay(&src).ok())
                .ok_or(KernelError::Forbidden)?,
            None => self
                .access
                .with_policies(&src)
                .map_err(|_| KernelError::Forbidden)?,
        };
        let e = Arc::new(e);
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
            let refs = entity_refs(source)?;
            if names_a_person(&refs) {
                return Err(KernelError::Refused(
                    refused("access.policy_invalid")
                        .with("detail", "a policy names a person by id"),
                ));
            }
            let eng = self.access.with_policies(source).map_err(|e| {
                KernelError::Refused(refused("access.policy_invalid").with("detail", e.to_string()))
            })?;
            // One probe per role the parsed policies name (comments and strings name none).
            let mut probes = vec![PrincipalInfo::default()];
            let mut roles: Vec<&str> = refs
                .iter()
                .filter(|(t, _)| of_type(t, "Role"))
                .map(|(_, id)| id.as_str())
                .collect();
            roles.sort_unstable();
            roles.dedup();
            for role in roles {
                let mut p = PrincipalInfo::single(role, vec![Uuid::new_v4()], vec![Uuid::new_v4()]);
                p.groups.insert(role.into(), vec![Uuid::new_v4()]);
                p.areas.insert(role.into(), vec!["area".into()]);
                p.hides.insert(role.into(), vec![Uuid::new_v4()]);
                p.rights.insert(role.into(), self.catalog.person_rights());
                p.reads = self.all_read_scopes()?;
                probes.push(p);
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
            let rec = Record::from([("source".to_string(), Value::Text(source.to_string()))]);
            self.write_version(&s.tx, ctx.tenant, rec).await
        }
        .await;
        self.finish(s, r).await
    }

    /// Publishes a tenant's overlay (ADR 004, k-policy-overlay): `grants` added to the pack's set, stored as an `add`
    /// row (its `source` empty; the text is compiled from the grants on this pack), live for the next request. Held to every check of [`policy_overlay::check`]
    /// on the union. The caller is a tenant-wide admin, judged on the pack's set alone: neither a union that no
    /// longer compiles nor an overlay that forbids settings edits stops the publish that repairs it.
    pub async fn publish_overlay(&self, ctx: &RequestCtx, grants: &[Grant]) -> PortResult<i64> {
        let s = self.open_on_pack(ctx).await?;
        let r = async {
            self.require_admin(&s)?;
            let wide = self.require_tenant_wide(&s, ctx).await;
            wide?;
            let now = self.clock.now(ctx.tenant).timestamp();
            let rights = self.catalog.person_rights();
            let reads = self.all_read_scopes()?;
            let people = self.people()?;
            let checked = policy_overlay::check(
                grants,
                &self.access,
                &self.catalog,
                &people,
                &reads,
                &rights,
                now,
            );
            checked.map_err(KernelError::Refused)?;
            let grants =
                serde_json::to_value(grants).map_err(|e| KernelError::Db(e.to_string()))?;
            let rec = Record::from([
                // Never the compiled grants: a binary that predates `kind` reads `source` as a whole set, and an
                // empty one refuses everything (fail closed) where the grants alone would drop the pack's forbids.
                ("source".to_string(), Value::Text(String::new())),
                ("kind".to_string(), Value::Text("add".into())),
                ("grants".to_string(), Value::Json(grants)),
            ]);
            self.write_version(&s.tx, ctx.tenant, rec).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The roles people hold (`access.role_order`): the only roles an overlay grants to.
    fn people(&self) -> Result<Vec<String>, KernelError> {
        let order = self.base_setting(crate::reach::ROLE_ORDER.0)?;
        Ok(policy_overlay::roles_of(Some(&order)))
    }

    /// The tenant's live `access_policies` row (its highest version), if it published one.
    pub(crate) async fn live_policies(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<Option<Record>, KernelError> {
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
        rows.first().map(|r| db::decode(t, r)).transpose()
    }

    /// Writes `rec` as the tenant's next policy version.
    async fn write_version(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        mut rec: Record,
    ) -> Result<i64, KernelError> {
        let t = self.internal("access_policies")?;
        let version = match self.live_policies(tx, tenant).await? {
            Some(r) => match r.get("version") {
                Some(Value::Int(v)) => v + 1,
                _ => 1,
            },
            None => 1,
        };
        rec.insert("version".to_string(), Value::Int(version));
        tx.query(&query::insert(t, tenant, &rec)?.0).await?;
        Ok(version)
    }
}

/// Every entity reference (`{"type": .., "id": ..}`, bare or under `__entity`) in a parsed policy set's policies
/// and templates (scope, conditions, sets, records), as (type, id). A source that does not parse is
/// `access.policy_invalid`.
fn entity_refs(source: &str) -> Result<Vec<(String, String)>, KernelError> {
    use std::str::FromStr;
    let invalid = |e: &dyn std::fmt::Display| {
        KernelError::Refused(refused("access.policy_invalid").with("detail", e.to_string()))
    };
    let set = cedar_policy::PolicySet::from_str(source).map_err(|e| invalid(&e))?;
    set_refs(&set)
}

impl AccessEngine {
    /// The roles this set's policies and templates name (`Role::"<id>"`, namespaced or not).
    pub fn role_names(&self) -> Result<std::collections::BTreeSet<String>, KernelError> {
        let refs = set_refs(&self.policies)?;
        Ok(refs
            .into_iter()
            .filter(|(t, _)| of_type(t, "Role"))
            .map(|(_, id)| id)
            .collect())
    }
}

/// [`entity_refs`] of a parsed set.
fn set_refs(set: &cedar_policy::PolicySet) -> Result<Vec<(String, String)>, KernelError> {
    let invalid = |e: &dyn std::fmt::Display| {
        KernelError::Refused(refused("access.policy_invalid").with("detail", e.to_string()))
    };
    let mut refs = vec![];
    for p in set.policies() {
        collect_refs(&p.to_json().map_err(|e| invalid(&e))?, &mut refs);
    }
    for t in set.templates() {
        collect_refs(&t.to_json().map_err(|e| invalid(&e))?, &mut refs);
    }
    Ok(refs)
}

fn collect_refs(v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    use serde_json::Value as J;
    match v {
        J::Object(m) => {
            if let (Some(J::String(t)), Some(J::String(id))) = (m.get("type"), m.get("id")) {
                out.push((t.clone(), id.clone()));
            }
            m.values().for_each(|v| collect_refs(v, out));
        }
        J::Array(a) => a.iter().for_each(|v| collect_refs(v, out)),
        _ => {}
    }
}

/// Whether an entity type is `name`, namespaced or not.
fn of_type(t: &str, name: &str) -> bool {
    t == name || t.strip_suffix(name).is_some_and(|ns| ns.ends_with("::"))
}

/// Whether any reference is of the person type (`User`, namespaced or not): a policy naming a person by id.
fn names_a_person(refs: &[(String, String)]) -> bool {
    refs.iter()
        .any(|(t, _)| of_type(t, crate::reach::PERSON_TYPE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> bool {
        names_a_person(&entity_refs(src).unwrap())
    }

    #[test]
    fn a_person_is_found_bare_or_namespaced_and_nothing_else_counts() {
        assert!(names(
            r#"permit (principal == User::"u1", action, resource);"#
        ));
        assert!(
            names(r#"permit (principal == Agency::User::"u1", action, resource);"#),
            "a namespaced person type is a person"
        );
        assert!(
            names(
                r#"permit (principal, action, resource) when { [A::B::User::"u1"].contains(principal) };"#
            ),
            "a deeper namespace inside a set is a person"
        );
        for (src, why) in [
            (
                r#"permit (principal in Role::"tutor", action, resource);"#,
                "a role",
            ),
            (
                r#"permit (principal == SuperUser::"u1", action, resource);"#,
                "a type ending in User",
            ),
            (
                r#"permit (principal == Agency::UserGroup::"g", action, resource);"#,
                "a namespaced type starting with User",
            ),
            (
                r#"permit (principal, action, resource) when { principal.name == "User::\"u1\"" };"#,
                "a string",
            ),
        ] {
            assert!(!names(src), "{why} is not a person");
        }
    }

    #[test]
    fn roles_come_from_the_parsed_policies_only() {
        let refs = entity_refs(
            "// Role::\"in_a_comment\"\npermit (principal in Role::\"tutor\", action, resource) when { context.note == \"Role::\\\"in_a_string\\\"\" };\npermit (principal in Agency::Role::\"parent\", action, resource);",
        )
        .unwrap();
        let mut roles: Vec<&str> = refs
            .iter()
            .filter(|(t, _)| of_type(t, "Role"))
            .map(|(_, id)| id.as_str())
            .collect();
        roles.sort_unstable();
        assert_eq!(roles, ["parent", "tutor"]);
    }
}
