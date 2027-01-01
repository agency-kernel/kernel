//! Roles and access, read only (bo-roles-access): for each role of the tenant's policy set, what it may do on each
//! entity type, as structured clauses a console words for its reader. The answer comes from the live engine (the
//! tenant's published set, else the pack's), so it says what `residual` enforces, forbids and all: the role is
//! probed like the publish check probes it (`policies.rs`), with stand-in ids for the caller, their scope, units,
//! children and pairs, and each stand-in in the residual is named back as what it stands for. Nothing here grants,
//! writes or reads a record.
use std::collections::BTreeSet;

use crate::creators::{CreatorLists, explain_kinds};
use kernel_api::{PortResult, RequestCtx, TenantId};
use serde::Serialize;

pub use crate::access::Clause;
use crate::access::{ACTIONS, StandIns};
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session};

/// What a reader asks: one role, entity type or action, or every one of them.
#[derive(Debug, Clone, Default)]
pub struct AccessQuery {
    pub role: Option<String>,
    pub entity: Option<String>,
    pub action: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AccessDoc {
    /// The roles of `access.role_order`, lowest first.
    pub roles: Vec<String>,
    /// The policy entity types a record can have.
    pub entities: Vec<String>,
    pub actions: Vec<String>,
    pub items: Vec<AccessItem>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AccessItem {
    pub role: String,
    pub entity: String,
    pub action: String,
    /// `always` (every record of the tenant), `never`, or `when` (the records `when` describes, less `unless`).
    pub decision: &'static str,
    /// Alternatives: a record qualifies when every clause of one of them holds. An empty alternative always holds.
    pub when: Vec<Vec<Clause>>,
    /// Alternatives that take a record out again (forbid rules).
    pub unless: Vec<Vec<Clause>>,
}

fn unknown(what: &str, name: &str) -> KernelError {
    KernelError::Refused(
        crate::error::refused("access.unknown_name")
            .with("what", what)
            .with("name", name),
    )
}

impl Kernel {
    /// `GET /v1/settings/access`: the same readers as `GET /v1/settings` (Cedar `view` on the tenant's settings).
    pub async fn access_explain(&self, ctx: &RequestCtx, q: &AccessQuery) -> PortResult<AccessDoc> {
        Ok(self.k_access_explain(ctx, q).await?)
    }

    pub(crate) async fn k_access_explain(
        &self,
        ctx: &RequestCtx,
        q: &AccessQuery,
    ) -> Result<AccessDoc, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let eng = self.engine(&s.tx, ctx.tenant).await?;
            let creators = self.creator_lists(&s, ctx).await?;
            let now = self.clock.now(ctx.tenant).timestamp();
            self.access_doc(&eng, ctx.tenant, q, now, &creators, &s.reader_lists)
        }
        .await;
        self.finish(s, r).await
    }

    /// The actions `role` may do on some record of `t`. A role that is none is refused.
    pub(crate) async fn role_may(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        role: &str,
    ) -> Result<BTreeSet<String>, KernelError> {
        let q = AccessQuery {
            role: Some(role.into()),
            entity: t.access.as_ref().map(|a| a.entity_type.to_string()),
            action: None,
        };
        let eng = self.engine(&s.tx, ctx.tenant).await?;
        let creators = self.creator_lists(s, ctx).await?;
        let now = self.clock.now(ctx.tenant).timestamp();
        let doc = self.access_doc(&eng, ctx.tenant, &q, now, &creators, &s.reader_lists)?;
        let some = doc.items.into_iter().filter(|x| x.decision != "never");
        Ok(some.map(|x| x.action).collect())
    }

    pub(crate) fn access_doc(
        &self,
        eng: &crate::access::AccessEngine,
        tenant: TenantId,
        q: &AccessQuery,
        now: i64,
        creators: &CreatorLists,
        readers: &crate::readers::Lists,
    ) -> Result<AccessDoc, KernelError> {
        let roles: Vec<String> = self
            .base_setting(crate::reach::ROLE_ORDER.0)?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str().map(String::from))
            .collect();
        let tables: Vec<_> = self
            .catalog
            .tables()
            .filter(|t| t.exposed)
            .filter_map(|t| Some((t, t.access.as_ref()?)))
            .collect();
        let entities: Vec<String> = tables
            .iter()
            .map(|(_, m)| m.entity_type.to_string())
            .collect();
        let actions: Vec<String> = ACTIONS.iter().map(|a| a.to_string()).collect();
        for (what, name, all) in [
            ("role", &q.role, &roles),
            ("entity", &q.entity, &entities),
            ("action", &q.action, &actions),
        ] {
            if let Some(n) = name
                && !all.contains(n)
            {
                return Err(unknown(what, n));
            }
        }
        let keep = |want: &Option<String>, x: &str| want.as_deref().is_none_or(|w| w == x);
        let p = StandIns::new(now);
        let mut items = Vec::new();
        for role in roles.iter().filter(|r| keep(&q.role, r)) {
            let mut who = p.principal(role);
            who.reads = crate::readers::read_scopes(readers);
            who.hides = crate::readers::hidden(readers);
            for (t, map) in tables
                .iter()
                .filter(|(_, m)| keep(&q.entity, m.entity_type))
            {
                for action in ACTIONS.iter().filter(|a| keep(&q.action, a)) {
                    let actor = kernel_api::ActorId(p.actor());
                    let r = eng.residual(map, tenant, actor, &who, action, now)?;
                    let r = self.explained_reader(t, role, r, readers)?;
                    let mut x = p.explain(&r, tenant);
                    x = crate::doers::explain_only(t, role, action, x);
                    if *action == "create" {
                        x = explain_kinds(t, role, creators, x);
                        x = crate::doers::explain_create(t, role, readers, x);
                    }
                    items.push(AccessItem {
                        role: role.to_string(),
                        entity: map.entity_type.to_string(),
                        action: action.to_string(),
                        decision: x.decision,
                        when: x.when,
                        unless: x.unless,
                    });
                }
            }
        }
        Ok(AccessDoc {
            roles,
            entities,
            actions,
            items,
        })
    }
}
