//! Who creates, moves or calls off which kind of record (blueprint `access.doers`): the agency lists the roles per
//! kind. Nothing here names an entity, a kind or a role.
//!
//! - **Policies are the ceiling.** What a list lets a role do is asked of the policies for the caller holding only their
//!   listed roles ([`Kernel::residual_as`]): a role opens nothing outside its own reach, and one held elsewhere nothing here.
//! - **Every path.** Creates, commands and updates ask it where they ask the policies, so a batch, a series edit and
//!   the row flags give one answer.
//! - **People only.** An automation or the platform is judged by its own policy, as `creators`.
//! - **The first record decides.** What a write's cascades do to related records is asked of the policies alone, for the
//!   roles listed for the first record: whoever may move a group session moves its parts with it, and moves none of them
//!   by itself.
//! - **Closed by default.** A kind nobody is listed for is done by nobody.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Cause, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::{Clause, Explained, Residual, both};
use crate::cascade::Trigger;
use crate::catalog::Table;
use crate::readers::{Lists, entries};
use crate::{Kernel, KernelError, Session, db, query};

/// `access.doers` as the kernel reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doers {
    /// The fields that say the kind, each with the value a create that gives none gets.
    of: Vec<(String, Option<String>)>,
    /// How many kinds there are.
    kinds: usize,
    pub(crate) create: Option<String>,
    pub(crate) commands: BTreeMap<String, String>,
    pub(crate) fields: BTreeMap<String, String>,
    only: Vec<String>,
    only_with: Option<String>,
    along: Option<manifest::AlongDecl>,
}

/// What a caller does with a record they edit.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Act<'a> {
    /// Runs this command.
    Command(&'a str),
    /// Changes these fields (those it sends, where it changes none).
    Update(&'a BTreeSet<&'a str>),
    /// Creates a record that belongs to it (`ref_edit`), as whoever creates such a record itself.
    Attach,
}

/// What the write now cascading was held to: its lists, and the kind of its record.
#[derive(Debug, Clone, Default)]
pub(crate) struct Led {
    keys: BTreeSet<String>,
    kind: Option<String>,
}

impl Doers {
    pub(crate) fn of(d: &manifest::DoersDecl, b: &manifest::Blueprint) -> Self {
        let options = |f: &String| b.field(f).map_or(0, |f| f.rules.options.len());
        let default = |f: &String| b.field(f)?.default.as_ref()?.as_str().map(str::to_string);
        Self {
            of: (d.of.iter()).map(|f| (f.clone(), default(f))).collect(),
            kinds: d.of.iter().map(options).product(),
            create: d.create.clone(),
            commands: d.commands.clone(),
            fields: d.fields.clone(),
            only: d.only.clone(),
            only_with: d.only_with.clone(),
            along: d.along.clone(),
        }
    }

    /// The kind of `rec` as an entry names it: `value:value`; `None` where a field holds none.
    pub(crate) fn kind(&self, rec: &Record) -> Option<String> {
        let v = self.of.iter().map(|(f, default)| match rec.get(f) {
            Some(Value::Text(v)) => Some(v.as_str()),
            None => default.as_deref(),
            Some(_) => None,
        });
        Some(v.collect::<Option<Vec<_>>>()?.join(":"))
    }

    /// Every setting it names: read with the other role lists when a session opens.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &String> {
        let some = self.create.iter().chain(self.commands.values());
        some.chain(self.fields.values())
            .chain(&self.only_with)
            .chain(self.along.iter().flat_map(|a| &a.any_of))
    }

    /// Whether the list `only_with` names `role`, for `kind` or (`None`) for any: always where there is none.
    fn with(&self, lists: &Lists, role: &str, kind: Option<&str>) -> bool {
        let on = |key| roles(lists, key, kind).iter().any(|r| r == role);
        self.only_with.as_deref().is_none_or(on)
    }

    /// The `only` roles that a list names for `act` on this kind of record; in a cascade (`led`), also those it names
    /// for the record it started from.
    fn named<'a>(&'a self, lists: &Lists, act: Act, kind: &str, led: &Led) -> Vec<&'a String> {
        let (all, any): (Vec<&String>, &[String]) = match act {
            Act::Command(c) => (self.commands.get(c).into_iter().collect(), &[]),
            Act::Attach => (self.create.iter().collect(), &[]),
            Act::Update(changed) => {
                let along = self.along.as_ref();
                let beside = |f: &str| along.is_some_and(|a| a.fields.iter().any(|x| x == f));
                if changed
                    .iter()
                    .any(|f| !self.fields.contains_key(*f) && !beside(f))
                {
                    return vec![];
                }
                let any = along.map_or(&[][..], |a| &a.any_of);
                (self.of_fields(changed).into_iter().collect(), any)
            }
        };
        let on = |key: &String, role: &String| {
            let first = led.kind.as_deref().filter(|_| led.keys.contains(key));
            entries(lists, key).any(|(r, k)| r == role && (k == kind || Some(k) == first))
        };
        let roles = self.only.iter().filter(|r| match all.is_empty() {
            true => any.iter().any(|k| on(k, r)),
            false => all.iter().all(|k| on(k, r)),
        });
        roles.filter(|r| self.with(lists, r, Some(kind))).collect()
    }

    /// The lists `w` was held to, and those of the fields it changed: its cascades write the same ones.
    pub(crate) fn asked(&self, w: &Trigger<'_>) -> Led {
        let run = w.command.and_then(|(name, _)| self.commands.get(name));
        let made = self.create.as_ref().filter(|_| w.ev.created);
        let now = |f: &str| w.before.is_none_or(|b| b.get(f) != w.rec.get(f));
        let set = w.ev.fields.iter().map(String::as_str).filter(|f| now(f));
        let by = run.into_iter().chain(made);
        Led {
            keys: by.chain(self.of_fields(&set.collect())).cloned().collect(),
            kind: self.kind(w.rec),
        }
    }

    /// The lists an update asks that changes `changed`.
    pub(crate) fn of_fields(&self, changed: &BTreeSet<&str>) -> BTreeSet<&String> {
        let hit = self
            .fields
            .iter()
            .filter(|(f, _)| changed.contains(f.as_str()));
        hit.map(|(_, key)| key).collect()
    }
}

/// What `role` creates in `t` as the page of what each role may do says it: `x`, what the policies let it create, less
/// the kinds whose list does not name it.
pub(crate) fn explain_create(t: &Table, role: &str, lists: &Lists, x: Explained) -> Explained {
    let created = t.doers.as_ref().and_then(|d| {
        let with = (d.only_with.as_ref()).filter(|_| d.only.iter().any(|r| r == role));
        Some((d, d.create.as_ref().or(with)?))
    });
    let Some((d, key)) = created.filter(|_| x.decision != "never") else {
        return x;
    };
    let mine = entries(lists, key).filter(|(r, _)| *r == role);
    let kinds: BTreeSet<&str> = mine.map(|(_, k)| k).collect();
    if kinds.len() == d.kinds {
        return x;
    }
    if kinds.is_empty() {
        return Explained {
            decision: "never",
            when: vec![],
            unless: vec![],
        };
    }
    let of_kind = |k: &&str| -> Vec<Clause> {
        let each = d.of.iter().zip(k.split(':'));
        each.map(|((f, _), v)| Clause::Compare {
            field: f.clone(),
            op: "eq",
            value: serde_json::Value::String(v.into()),
        })
        .collect()
    };
    let every = vec![vec![]];
    let when = if x.when.is_empty() { &every } else { &x.when };
    let when = when.iter().flat_map(|w| {
        let with = |k| w.iter().cloned().chain(of_kind(k)).collect();
        kinds.iter().map(with).collect::<Vec<_>>()
    });
    Explained {
        decision: "when",
        when: when.collect(),
        unless: x.unless,
    }
}

/// `x` for a role that does `action` in `t` only by listed acts, or only beside another record: the page speaks of the
/// plain action, which it has not.
pub(crate) fn explain_only(t: &Table, role: &str, action: &str, x: Explained) -> Explained {
    let by = |roles: &[String]| roles.iter().any(|r| r == role);
    let bound = match action {
        "edit" => t.doers.as_ref().is_some_and(|d| by(&d.only)),
        "create" => t.create_beside.as_ref().is_some_and(|b| by(&b.roles)),
        _ => false,
    };
    if !bound {
        return x;
    }
    Explained {
        decision: "never",
        when: vec![],
        unless: vec![],
    }
}

impl Kernel {
    /// The caller's roles that count for `action` on `t`: every one (`None`), or without the `only` roles of its
    /// declaration that no list names for `act` on `rec`.
    pub(crate) fn counted_roles(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        action: &str,
        act: Option<(Act, &Record)>,
    ) -> Option<Vec<String>> {
        let d = (t.doers.as_ref()).filter(|_| action == "edit" && ctx.cause == Cause::User)?;
        let held = &s.principal.roles;
        if !d.only.iter().any(|r| held.contains(r)) {
            return None;
        }
        let kind = act.and_then(|(act, rec)| Some((act, d.kind(rec)?)));
        let led = s.led();
        let named = kind.map_or(vec![], |(act, k)| d.named(&s.reader_lists, act, &k, &led));
        let counts = |r: &&String| !d.only.contains(r) || named.contains(r);
        Some(held.iter().filter(counts).cloned().collect())
    }

    /// What the policies let the caller edit of `t` by `act` on a record like `rec`.
    pub(crate) fn edit_residual(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        act: Act,
        rec: &Record,
    ) -> Result<Residual, KernelError> {
        let roles = self.counted_roles(s, ctx, t, "edit", Some((act, rec)));
        let own = self.residual_as(s, ctx, t, roles.as_deref(), "edit")?;
        self.as_reader(s, ctx, t, own)
    }

    /// What the caller may write of the record a new one belongs to (`rec` of `t`, `ref_edit`): what they edit of it,
    /// and an `only` role where it creates such a record itself.
    pub(crate) async fn attach_residual(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Residual, KernelError> {
        if self.counted_roles(s, ctx, t, "edit", None).is_none() {
            return self.residual(s, ctx, t, "edit");
        }
        let view = self.residual(s, ctx, t, "view")?;
        if view == Residual::Never {
            return Ok(view);
        }
        let read = query::select_by_id(t, ctx.tenant, id, &view)?;
        match s.tx.query(&read).await?.first() {
            Some(row) => self.edit_residual(s, ctx, t, Act::Attach, &db::decode(t, row)?),
            None => Ok(Residual::Never),
        }
    }

    /// `may`, what the caller creates of `t`, without the roles that create one only beside the record it belongs to
    /// (`create.beside`), unless this unit of work created that record, and without the `only` roles that `only_with`
    /// does not name for its kind.
    pub(crate) fn created_beside(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rec: &Record,
        may: Residual,
    ) -> Result<Residual, KernelError> {
        if ctx.cause != Cause::User {
            return Ok(may);
        }
        let made = |field: &str| match rec.get(field) {
            Some(Value::Uuid(id)) => s.created.lock().is_ok_and(|c| c.contains(id)),
            _ => false,
        };
        let beside = t.create_beside.as_ref().filter(|b| !made(&b.field));
        let kind = t.doers.as_ref().and_then(|d| d.kind(rec));
        let counts = |r: &&String| {
            let with =
                |d: &Doers| !d.only.contains(r) || d.with(&s.reader_lists, r, kind.as_deref());
            beside.is_none_or(|b| !b.roles.contains(r)) && t.doers.as_ref().is_none_or(with)
        };
        let held = &s.principal.roles;
        let kept: Vec<String> = held.iter().filter(counts).cloned().collect();
        if kept.len() == held.len() {
            return Ok(may);
        }
        Ok(both(
            may,
            self.residual_as(s, ctx, t, Some(&kept), "create")?,
        ))
    }

    /// `may`, what the policies let the caller do (`action`) with records of `t`, held to the roles each of `keys` lists
    /// for the kind of `rec`.
    pub(crate) fn done_by_listed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        (action, keys): (&str, &BTreeSet<&String>),
        rec: &Record,
        may: Residual,
    ) -> Result<Residual, KernelError> {
        let Some(d) = t.doers.as_ref().filter(|_| ctx.cause == Cause::User) else {
            return Ok(may);
        };
        let led = s.led().keys;
        let mut out = may;
        for key in keys.iter().filter(|k| !led.contains(**k)) {
            let Some(kind) = d.kind(rec) else {
                return Ok(Residual::Never);
            };
            let listed = roles(&s.reader_lists, key, Some(&kind));
            out = both(out, self.residual_as(s, ctx, t, Some(&listed), action)?);
        }
        Ok(out)
    }

    /// Whether the caller creates some kind of record of `t`: what its list leaves of `may`.
    pub(crate) fn creates_as_listed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        may: bool,
    ) -> Result<bool, KernelError> {
        let d = (t.doers.as_ref()).filter(|_| may && ctx.cause == Cause::User);
        let Some(d) = d else {
            return Ok(may);
        };
        let listed = match &d.create {
            Some(key) => roles(&s.reader_lists, key, None),
            None => {
                let counts = |r: &&String| !d.only.contains(r) || d.with(&s.reader_lists, r, None);
                s.principal.roles.iter().filter(counts).cloned().collect()
            }
        };
        Ok(self.residual_as(s, ctx, t, Some(&listed), "create")? != Residual::Never)
    }
}

/// The roles `key` lists, for `kind` or (`None`) for any.
fn roles(lists: &Lists, key: &str, kind: Option<&str>) -> Vec<String> {
    let of = entries(lists, key).filter(|(_, k)| kind.is_none_or(|w| w == *k));
    let roles: BTreeSet<&str> = of.map(|(role, _)| role).collect();
    roles.into_iter().map(str::to_string).collect()
}
