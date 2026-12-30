//! Who creates which kind of record (blueprint `create.by_role`): the agency lists, per kind, the roles that create it.
//! Nothing here names an entity, a kind or a role.
//!
//! - **Policies are the ceiling.** The create is decided by the access policies twice: for the caller, and for the
//!   caller holding only their listed roles. A setting therefore opens nothing a policy does not permit, and a role reaches only its own units:
//!   a coordinator of one site who holds another role elsewhere creates at that site only.
//! - **A change of kind is a create of the new one.** Otherwise a kind the caller may create would be a way to the
//!   others ([`Kernel::check_new_kind`], on every write path through `Kernel::apply`).
//! - **People only.** The setting says which staff create; an automation or the platform is judged by its own policy.
use std::collections::BTreeMap;

use kernel_api::{Cause, Record, RequestCtx, Uuid, Value};

use crate::access::{Clause, Explained, Residual};
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session, query};

/// The roles listed per table and kind.
pub(crate) type CreatorLists = BTreeMap<(&'static str, String), Vec<String>>;

/// What `role` creates in `t` as the page of what each role may do says it: `x`, what the policies let it create,
/// less the kinds whose list does not name it.
pub(crate) fn explain_kinds(
    t: &Table,
    role: &str,
    lists: &CreatorLists,
    x: Explained,
) -> Explained {
    let Some(b) = t.create_by_role.as_ref().filter(|_| x.decision != "never") else {
        return x;
    };
    let kinds: Vec<&String> = b
        .roles
        .keys()
        .filter(|k| {
            lists
                .get(&(t.name, k.to_string()))
                .is_some_and(|l| l.iter().any(|r| r == role))
        })
        .collect();
    if kinds.len() == b.roles.len() {
        return x;
    }
    if kinds.is_empty() {
        return Explained {
            decision: "never",
            when: vec![],
            unless: vec![],
        };
    }
    let every = vec![vec![]];
    let when = if x.when.is_empty() { &every } else { &x.when };
    let of_kind = |k: &String| Clause::Compare {
        field: b.field.clone(),
        op: "eq",
        value: serde_json::Value::String(k.clone()),
    };
    Explained {
        decision: "when",
        when: when
            .iter()
            .flat_map(|w| {
                kinds
                    .iter()
                    .map(|k| w.iter().cloned().chain([of_kind(k)]).collect())
            })
            .collect(),
        unless: x.unless,
    }
}

impl Kernel {
    /// The roles the agency lists for `key`.
    async fn creator_roles(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        key: &str,
    ) -> Result<Vec<String>, KernelError> {
        Ok(self
            .setting_in_str(&s.tx, ctx.tenant, key)
            .await?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect())
    }

    /// The roles listed for each kind of each table that tells kinds apart, for the page of what each role may do.
    pub(crate) async fn creator_lists(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<CreatorLists, KernelError> {
        let mut out = CreatorLists::new();
        for t in self.catalog.tables() {
            for (kind, key) in t.create_by_role.iter().flat_map(|b| &b.roles) {
                let listed = self.creator_roles(s, ctx, key).await?;
                out.insert((t.name, kind.clone()), listed);
            }
        }
        Ok(out)
    }

    /// The caller's create condition for a record of `t` whose kind is `kind`.
    async fn create_of_kind(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        kind: &str,
    ) -> Result<Residual, KernelError> {
        let Some(key) = t.create_by_role.as_ref().and_then(|b| b.roles.get(kind)) else {
            return Ok(Residual::Never);
        };
        let listed = self.creator_roles(s, ctx, key).await?;
        self.create_listed(s, ctx, t, &listed)
    }

    /// What the caller creates in `t` holding only their `listed` roles. How far each reads is the agency's own word,
    /// also where the pack says another (`by_pack` false): a role the agency keeps to its sites creates there. What a
    /// role creates at all stays the policies'.
    fn create_listed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        listed: &[String],
    ) -> Result<Residual, KernelError> {
        self.residual_held(s, ctx, t, Some(listed), false, "create")
    }

    /// The caller's create condition for the record `fields`: the policies', for the roles listed for its kind.
    pub(crate) async fn create_residual(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
    ) -> Result<Residual, KernelError> {
        match (&t.create_by_role, ctx.cause) {
            (Some(b), Cause::User) => match fields.get(&b.field) {
                Some(Value::Text(kind)) => self.create_of_kind(s, ctx, t, kind).await,
                _ => Ok(Residual::Never),
            },
            _ => self.residual(s, ctx, t, "create"),
        }
    }

    /// The kinds the caller creates somewhere, by field: `None` when `t` does not tell kinds apart.
    pub(crate) async fn creatable_kinds(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<BTreeMap<String, Vec<String>>>, KernelError> {
        let Some(b) = t
            .create_by_role
            .as_ref()
            .filter(|_| ctx.cause == Cause::User)
        else {
            return Ok(None);
        };
        let mut kinds = vec![];
        // Agencies list the same roles for several kinds: the policies are asked once per list.
        let mut asked: BTreeMap<Vec<String>, bool> = BTreeMap::new();
        for (kind, key) in &b.roles {
            let listed = self.creator_roles(s, ctx, key).await?;
            let some = match asked.get(&listed) {
                Some(v) => *v,
                None => self.create_listed(s, ctx, t, &listed)? != Residual::Never,
            };
            asked.insert(listed, some);
            if some {
                kinds.push(kind.clone());
            }
        }
        Ok(Some(BTreeMap::from([(b.field.clone(), kinds)])))
    }

    /// May the caller create some record of `t` (a bulk create is planned; each item is then judged on its own).
    pub(crate) async fn creates_some(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<bool, KernelError> {
        Ok(match self.creatable_kinds(s, ctx, t).await? {
            Some(k) => k.values().any(|v| !v.is_empty()),
            None => self.residual(s, ctx, t, "create")? != Residual::Never,
        })
    }

    /// A row whose kind this write changed (`before` to `rec`) is one the caller could create as it now is; else 403
    /// and the unit of work keeps nothing.
    pub(crate) async fn check_new_kind(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        before: &Record,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let Some(b) = t
            .create_by_role
            .as_ref()
            .filter(|_| ctx.cause == Cause::User)
        else {
            return Ok(());
        };
        if before.get(&b.field) == rec.get(&b.field) {
            return Ok(());
        }
        let allowed = match self.create_residual(s, ctx, t, rec).await? {
            Residual::Always => true,
            Residual::Never => false,
            r => !s
                .tx
                .query(&query::exists_by_id(t, ctx.tenant, id, &r)?)
                .await?
                .is_empty(),
        };
        if allowed {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        }
    }
}
