//! Records: list, get, create, update, batches and dry runs, with their trail rows (the `Records` port).
use kernel_api::{
    ListQuery, PortResult, Reason, Record, RecordId, Records, RequestCtx, Value, Write,
};
use uuid::Uuid;

use crate::access::Residual;
use crate::agency_fields::OwnWrite;
use crate::agency_rules::Sends;
use crate::catalog::Table;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::tenant_fields::Checked;
use crate::{Kernel, KernelError, Session, automations, command, db, integrity, query};

/// A command's subject (who may perform it) is fixed at create: rewriting it, by a plain update or by the
/// `fields` of any command, would hand the command to someone else (ADR 004). Every such field is refused.
pub(crate) fn subjects_fixed(t: &Table, fields: &Record) -> Vec<Reason> {
    let hit: std::collections::BTreeSet<&String> = t
        .commands
        .values()
        .filter_map(|c| c.subject_field.as_ref())
        .filter(|f| fields.contains_key(*f))
        .collect();
    hit.into_iter()
        .map(|f| Reason::new("field.immutable").with("field", f.as_str()))
        .collect()
}

pub(crate) fn text_of(r: &Record, f: &str) -> Option<String> {
    match r.get(f) {
        Some(Value::Text(s)) => Some(s.clone()),
        _ => None,
    }
}

/// Every refusal of a stage as one 422 (planning step 5): nothing when the list is empty.
pub(crate) fn invalid_all(refusals: Vec<Reason>) -> Result<(), KernelError> {
    match Reason::gather(refusals) {
        Some(r) => Err(KernelError::Invalid(r)),
        None => Ok(()),
    }
}

/// The 422 of a check, kept with the others of its stage; any other error is not a refusal of the fields.
pub(crate) fn keep(out: &mut Vec<Reason>, r: Result<(), KernelError>) -> Result<(), KernelError> {
    match r {
        Err(KernelError::Invalid(r)) => {
            out.push(r);
            Ok(())
        }
        other => other,
    }
}

impl Kernel {
    /// H9: every json value written to a column with a declared schema must fit it (all such fields at once).
    pub(crate) fn json_refusals(&self, t: &Table, fields: &Record) -> Vec<Reason> {
        let mut out = vec![];
        for (name, v) in fields {
            if let (Some(c), Value::Json(j)) = (t.column(name), v)
                && let Err(path) = self.catalog.check_json(c, j)
            {
                out.push(
                    Reason::new("field.schema_mismatch")
                        .with("field", name.as_str())
                        .with("path", path),
                );
            }
        }
        out
    }

    /// Writes the trail row of a change that keeps no values, in the change's transaction.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn trail(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        action: &str,
        from: Option<String>,
        to: Option<String>,
        inputs: Option<&Record>,
    ) -> Result<(), KernelError> {
        self.trail_change(tx, ctx, t, id, action, from, to, inputs, None)
            .await
    }

    /// Writes the trail row of a change, in the change's transaction. `rows`: the record before and after it, whose
    /// kept fields (blueprint `history`) leave their old and new value when they differ.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn trail_change(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        action: &str,
        from: Option<String>,
        to: Option<String>,
        inputs: Option<&Record>,
        rows: Option<(&Record, &Record)>,
    ) -> Result<(), KernelError> {
        let tt = self.internal("trail")?;
        let mut changes = rows
            .and_then(|(before, after)| crate::history::changes(t, before, after))
            .unwrap_or_default();
        if let Some((_, after)) = rows {
            self.short_names_leave_none(tx, ctx.tenant, t, id, after, &mut changes)
                .await?;
        }
        let changes = if changes.is_empty() {
            Value::Null
        } else {
            Value::Json(changes.into())
        };
        let opt = |v: Option<String>| v.map_or(Value::Null, Value::Text);
        let inputs = inputs.map_or(Value::Null, |i| {
            Value::Json(
                i.iter()
                    .map(|(k, v)| (k.clone(), command::value_json(v)))
                    .collect::<serde_json::Map<_, _>>()
                    .into(),
            )
        });
        let rec = Record::from([
            ("inputs".to_string(), inputs),
            ("changes".to_string(), changes),
            ("entity".to_string(), Value::Text(t.name.to_string())),
            ("record_id".to_string(), Value::Uuid(id)),
            ("action".to_string(), Value::Text(action.to_string())),
            ("actor_id".to_string(), Value::Uuid(ctx.actor.0)),
            ("subject_id".to_string(), Value::Uuid(ctx.subject.0)),
            (
                "cause".to_string(),
                Value::Text(ctx.cause.as_str().to_string()),
            ),
            ("from_state".to_string(), opt(from)),
            ("to_state".to_string(), opt(to)),
        ]);
        tx.query(&query::insert(tt, ctx.tenant, &rec)?.0).await?;
        Ok(())
    }

    pub(crate) async fn k_list(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        q: ListQuery,
    ) -> Result<Vec<Record>, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = self.s_list(&s, ctx, entity, q).await;
        self.finish(s, r).await
    }

    /// A list read in the caller's session (a job's unit of work reads what its own writes did).
    pub(crate) async fn s_list(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        q: ListQuery,
    ) -> Result<Vec<Record>, KernelError> {
        let t = self.exposed(entity)?;
        // A module's typed filter goes through the back-office filter's checks before any read (contract,
        // operators, values, limits), then is compiled with the caller's view of every reference target.
        let plan = match &q.filter {
            Some(f) => Some(crate::filter::check(
                t,
                &crate::filter::from_port(f),
                &self.limits.filter,
            )?),
            None => None,
        };
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        let r = self.residual(s, ctx, t, "view")?;
        if r == Residual::Never {
            return Ok(vec![]);
        }
        let compiled = match plan {
            Some(p) => Some(self.compile_filter(s, ctx, t, p).await?),
            None => None,
        };
        let masks = self.label_masks(s, ctx, t)?;
        let rows =
            s.tx.query(&query::select_list_with(
                t,
                ctx.tenant,
                &q,
                compiled.as_ref(),
                &r,
                self.limits.list,
                &[],
                &masks,
                &[],
            )?)
            .await?;
        rows.iter().map(|row| db::decode(t, row)).collect()
    }

    pub(crate) async fn k_get(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<Record, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = self.s_get(&s, ctx, entity, id).await;
        self.finish(s, r).await
    }

    /// One record read in the caller's session.
    pub(crate) async fn s_get(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<Record, KernelError> {
        self.s_get_in(s, ctx, entity, id, false).await
    }

    /// The caller's own record (G86 "my profile"): one whose person attribute is the caller, inside their view;
    /// another person's reads as not found, like an id nobody holds.
    pub async fn get_own(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> PortResult<Record> {
        let s = self.open(ctx, false).await?;
        let r = self.s_get_in(&s, ctx, entity, id, true).await;
        Ok(self.finish(s, r).await?)
    }

    pub(crate) async fn s_get_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        own: bool,
    ) -> Result<Record, KernelError> {
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        let r = self.residual(s, ctx, t, "view")?;
        // G41: the rows the reader may read as a summary only, too (their other fields masked, `label_masks`).
        let r = self.summary_rows(s, ctx, t, r)?;
        if r == Residual::Never {
            return Err(KernelError::NotFound);
        }
        // G86: only the caller's own record.
        let r = if own {
            crate::self_edit::mine(t, ctx, r)?
        } else {
            r
        };
        let masks = self.label_masks(s, ctx, t)?;
        let rows =
            s.tx.query(&query::select_by_id_masked(
                t, ctx.tenant, id.0, &r, &masks,
            )?)
            .await?;
        rows.first()
            .map(|row| db::decode(t, row))
            .ok_or(KernelError::NotFound)?
    }

    pub(crate) async fn k_create(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        fields: Record,
    ) -> Result<Record, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_create(s, ctx, entity, fields.clone())
            .await)
    }

    /// A create whose fields a client sent (the generic HTTP edge, its preview included). The client never chooses
    /// the id, on every entity, whether or not its blueprint closes the create fields: the id is unique per tenant,
    /// so a chosen one would tell a hidden record's existence apart (409 `record.duplicate` against 201, GA17).
    /// Module code names ids through the port (`Records::create`, a unit of work's `Write::Create`), unchanged.
    pub async fn client_create(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        fields: Record,
        dry_run: bool,
    ) -> PortResult<Record> {
        let fields = self.client_create_fields(entity, fields)?;
        if !dry_run {
            return Ok(self.k_create(ctx, entity, fields).await?);
        }
        let w = Write::Create {
            entity: entity.to_string(),
            fields,
        };
        let out = self.k_dry_run(ctx, vec![w]).await?;
        Ok(out.into_iter().next().unwrap_or_default())
    }

    /// A client create's fields with the tenant's own fields asked for, or the refusal of a chosen id (with every
    /// other field refusal of the create, planning step 5).
    fn client_create_fields(&self, entity: &str, fields: Record) -> PortResult<Record> {
        let t = self.exposed(entity)?;
        let mut fields = fields;
        crate::tenant_fields::asked(t, &mut fields);
        if fields.contains_key(t.id_column) {
            // The chosen id is refused with every other field refusal of the create (planning step 5).
            let mut rest = fields.clone();
            rest.remove(t.id_column);
            crate::tenant_fields::take(t, &mut rest);
            let mut bad = vec![Reason::new("field.not_creatable").with("field", t.id_column)];
            bad.extend(self.create_field_refusals(t, &rest)?);
            return Err(KernelError::Invalid(
                Reason::gather(bad).ok_or(KernelError::Db("refusals vanished".into()))?,
            )
            .into());
        }
        Ok(fields)
    }

    /// A client create with its one-to-one children (`create.with`: a school and its site profile), in one unit of
    /// work: this record, then each child with its `by` set to this record's id, each write through the same
    /// checks as a create on its own (access, rules, closed fields, RLS). Neither is kept unless every write passes;
    /// a refusal names its write (`write`: 0 the record, 1.. the children in order). The client chooses no id and
    /// no `by`: the id is the port's, made here, so it tells nothing of other rows (GA17). `children` holds each
    /// child's table and its fields; only the blueprint's declared children are taken.
    pub async fn client_create_with(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        fields: Record,
        children: Vec<(&str, Record)>,
        dry_run: bool,
    ) -> PortResult<(Record, Vec<Record>)> {
        if children.is_empty() {
            return Ok((
                self.client_create(ctx, entity, fields, dry_run).await?,
                vec![],
            ));
        }
        let writes = self.client_create_writes(entity, fields, children)?;
        let mut out = match dry_run {
            true => self.k_dry_run(ctx, writes).await?,
            false => self.k_batch(ctx, writes).await?,
        }
        .into_iter();
        let rec = out.next().unwrap_or_default();
        Ok((rec, out.collect()))
    }

    /// [`Kernel::client_create_with`] under a replay key (k-offline-queue, `replay`): the same create sent again
    /// with the key answers its first records and writes nothing. Each record as the edge returns it, in order.
    pub async fn client_create_once(
        &self,
        ctx: &RequestCtx,
        key: &str,
        entity: &str,
        fields: Record,
        children: Vec<(&str, Record)>,
    ) -> PortResult<(crate::Once, Vec<serde_json::Value>)> {
        let mut print = format!("{entity}/create/{}", crate::browse::record_json(&fields));
        for (table, rec) in &children {
            print.push_str(&format!("/{table}/{}", crate::browse::record_json(rec)));
        }
        let writes = match children.is_empty() {
            true => vec![Write::Create {
                entity: entity.to_string(),
                fields: self.client_create_fields(entity, fields)?,
            }],
            false => self.client_create_writes(entity, fields, children)?,
        };
        self.keyed(ctx, key, print, entity, None, writes).await
    }

    /// The writes of a client create with its children: this record with an id made here, then each child with its
    /// `by` set to it; a chosen id or `by` is refused.
    fn client_create_writes(
        &self,
        entity: &str,
        fields: Record,
        children: Vec<(&str, Record)>,
    ) -> PortResult<Vec<Write>> {
        let t = self.exposed(entity)?;
        let mut bad = vec![];
        let chosen_id = fields.contains_key(t.id_column);
        if chosen_id {
            bad.push(Reason::new("field.not_creatable").with("field", t.id_column));
        }
        let mut kids = Vec::with_capacity(children.len());
        for (table, rec) in children {
            let Some(&(name, _, by)) = t.create_with.iter().find(|(_, tb, _)| *tb == table) else {
                return Err(KernelError::Invalid(
                    Reason::new("entity.unknown").with("entity", table),
                )
                .into());
            };
            let c = self.exposed(table)?;
            if c.create_module_only {
                return Err(KernelError::Refused(Reason::new("record.module_only")).into());
            }
            for f in [c.id_column, by] {
                if rec.contains_key(f) {
                    // named as the client sends it: the child's entity, then the field
                    bad.push(
                        Reason::new("field.not_creatable").with("field", format!("{name}.{f}")),
                    );
                }
            }
            let mut rec = rec;
            crate::tenant_fields::asked(c, &mut rec);
            kids.push((c, by, rec));
        }
        if let Some(r) = Reason::gather(bad) {
            return Err(KernelError::Invalid(r).into());
        }
        let id = Uuid::now_v7();
        let mut parent = fields;
        crate::tenant_fields::asked(t, &mut parent);
        parent.insert(t.id_column.to_string(), Value::Uuid(id));
        let mut writes = vec![Write::Create {
            entity: t.name.to_string(),
            fields: parent,
        }];
        for (c, by, mut rec) in kids {
            rec.insert(by.to_string(), Value::Uuid(id));
            writes.push(Write::Create {
                entity: c.name.to_string(),
                fields: rec,
            });
        }
        Ok(writes)
    }

    /// Every field refusal of a create's `fields`, without the database (422, planning step 5): json schemas,
    /// fields the blueprint does not let a create set, a record no lifecycle variant fits, and the builders' own
    /// field checks on the row as it would be inserted (the initial state filled in). The create path and the
    /// client create (which also refuses a chosen id) answer them together.
    pub(crate) fn create_field_refusals(
        &self,
        t: &Table,
        fields: &Record,
    ) -> Result<Vec<Reason>, KernelError> {
        let mut bad = self.json_refusals(t, fields);
        // A blueprint may close the list of fields a create sets (the rest through commands or the kernel).
        // Kernel-owned columns are left to the builder, which names them `field.kernel_owned`. The id is the
        // port's own (generated when absent, `Records::create`): a module that links records within one unit of
        // work names them up front. The HTTP edge keeps refusing a client's id (`records::create`).
        if let Some(allowed) = &t.create_fields {
            bad.extend(
                fields
                    .keys()
                    .filter(|f| {
                        !allowed.contains(f)
                            && **f != t.id_column
                            && !t.column(f).is_some_and(|c| c.kernel_owned)
                    })
                    .map(|f| Reason::new("field.not_creatable").with("field", f.as_str())),
            );
        }
        let mut row = fields.clone();
        match t.lifecycle_of(fields) {
            Ok(Some((lc, _))) => {
                row.entry(lc.field.clone())
                    .or_insert_with(|| Value::Text(lc.initial.clone()));
            }
            Ok(None) => {}
            Err(KernelError::Invalid(r)) => bad.push(r),
            Err(e) => return Err(e),
        }
        bad.extend(query::field_refusals(t, &row, true));
        Ok(bad)
    }

    /// Fields only some roles set (blueprint `access.set_by`): a write gives one a new value only for a caller who
    /// holds a role its setting lists.
    async fn check_set_by(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: Option<&Record>,
        fields: &Record,
    ) -> Result<(), KernelError> {
        for (f, key) in &t.set_by {
            let old = cur.and_then(|c| c.get(f)).unwrap_or(&Value::Null);
            if fields.get(f).is_none_or(|v| v == old) {
                continue;
            }
            let roles = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
            let held = roles.as_array().is_some_and(|a| {
                a.iter().any(|r| {
                    r.as_str()
                        .is_some_and(|r| s.principal.roles.iter().any(|x| x == r))
                })
            });
            if !held {
                return Err(KernelError::Refused(
                    refused("field.role_only").with("field", f.as_str()),
                ));
            }
        }
        crate::self_edit::own_only(t, ctx, cur, fields)?;
        crate::self_edit::own_right(t, ctx, cur, fields)
    }

    /// Multi-selects that take only the values a setting lists (blueprint `access.values_from`): a write may keep a
    /// value the record holds or take one away, but adds only a listed one.
    async fn check_values_from(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: Option<&Record>,
        fields: &Record,
    ) -> Result<(), KernelError> {
        let items = |r: Option<&Record>, f: &str| match r.and_then(|r| r.get(f)) {
            Some(Value::Json(serde_json::Value::Array(a))) => a.clone(),
            _ => vec![],
        };
        for (f, key) in &t.values_from {
            let old = items(cur, f);
            let mut added = items(Some(fields), f);
            added.retain(|v| !old.contains(v));
            if added.is_empty() {
                continue;
            }
            let listed = self.setting_in_str(&s.tx, ctx.tenant, key).await?;
            let listed = listed.as_array().cloned().unwrap_or_default();
            if added.iter().any(|v| !listed.contains(v)) {
                let names = listed.iter().filter_map(|v| v.as_str());
                let names: Vec<String> = names.map(str::to_string).collect();
                return Err(KernelError::Invalid(
                    Reason::new("field.not_an_option")
                        .with("field", f.as_str())
                        .with("options", names),
                ));
            }
        }
        Ok(())
    }

    pub(crate) async fn s_create(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        mut fields: Record,
    ) -> Result<Record, KernelError> {
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        // Every field refusal of the create at once (422, planning step 5), after the caller's own fields (G35): a
        // create for someone else is refused first and learns nothing of their rows.
        crate::self_edit::as_caller(t, ctx, &mut fields)?;
        crate::self_edit::not_caller(t, ctx, &fields)?;
        let mut sent = crate::tenant_fields::take(t, &mut fields);
        invalid_all(self.create_field_refusals(t, &fields)?)?;
        let mut state = None;
        // The variant the record will run is chosen by its fixed fields as given (or their defaults).
        let lc = t.lifecycle_of(&fields)?.map(|(lc, _)| lc);
        if let Some(lc) = lc {
            fields
                .entry(lc.field.clone())
                .or_insert_with(|| Value::Text(lc.initial.clone()));
        }
        if let Some(lc) = lc {
            if fields.get(&lc.field) != Some(&Value::Text(lc.initial.clone())) {
                return Err(KernelError::Refused(
                    refused("lifecycle.initial_state")
                        .with("entity", t.name)
                        .with("expected", lc.initial.as_str()),
                ));
            }
            state = Some(lc.initial.clone());
        }
        let r = self.create_residual(s, ctx, t, &fields).await?;
        let by = t.doers.iter().flat_map(|d| &d.create).collect();
        let r = self.done_by_listed(s, ctx, t, ("create", &by), &fields, r)?;
        let r = self.created_beside(s, ctx, t, &fields, r)?;
        if r == Residual::Never {
            return Err(KernelError::Forbidden);
        }
        self.check_set_by(s, ctx, t, None, &fields).await?;
        self.check_values_from(s, ctx, t, None, &fields).await?;
        self.check_refs(s, ctx, t, None, &fields, true).await?;
        self.check_reader_of(s, ctx, t, &fields).await?;
        // What the caller gave, for the form rules: not what is stamped or copied below.
        let given = fields.clone();
        // The tenant's own values the row is stamped with (`create.from_settings`), never the client's.
        self.stamp_settings(&s.tx, ctx.tenant, t, &mut fields)
            .await?;
        // Copies from the parent the creator was just shown to see (G30), for the fields the create leaves out.
        self.copy_from_parent(s, ctx, t, &mut fields).await?;
        // Form rules (ADR 033). Where the create touches an internal field, their refusal waits for the field mask of
        // the row as inserted, so it tells nothing to a caller who may not see that field.
        let rules = self.rules_of(s, ctx, t, Sends::Create).await?;
        let later = self.heard_later(s, ctx, t, &rules)?;
        let masked = later || !crate::masks::create_touches(t, &fields).is_empty();
        let before = later.then(|| (fields.clone(), sent.clone()));
        let x = OwnWrite::Create(sent.as_mut());
        let mut form = self
            .rule_write(s, ctx, (t, &rules), None, &given, &mut fields, x)
            .await?;
        if !masked {
            form.take().map_or(Ok(()), Err)?;
        }
        // A membership lists at most the configured number of children (any writer), and one a user creates is
        // within their reach: role rank and scope (kernel `reach`).
        self.check_children_count(t, &fields)?;
        self.check_membership_write(s, ctx, t, &fields).await?;
        // The insert, the create condition and the record rules on the row as stored (GD15, steps 3b and 4).
        let (rec, id) = self.insert_record(s, ctx, t, &fields, &r).await?;
        if let Ok(mut c) = s.created.lock() {
            c.insert(id);
        }
        if let Some(refused) = form {
            let Some(before) = before else {
                return Err(refused);
            };
            self.heard(s, ctx, (t, &rules), id, (&given, before))
                .await?;
        }
        // A person's second record of a kind only by who may change their first (k-access-end, f-guardian-child).
        self.check_kind_held(s, ctx, t, &rec, id).await?;
        // A `ref_covers` reference stays in its target's branch: after the create condition, so a unit outside the
        // caller's reach answers like any create there, never with this reason (a refusal rolls the insert back).
        self.check_ref_covers(s, ctx, t, &rec, &fields).await?;
        // A sign-in invitation only for a person in the caller's reach (core contract, kernel `identity`): after the
        // create condition, in the same transaction (a refusal rolls the insert back).
        self.check_new_invitation(s, ctx, t, &fields).await?;
        // A tenant's fields, on the row as stored: who reads them there may fill them (ADR 038).
        let mut told = None;
        if let Some(x) = &sent {
            let (x, bad) = self.check_tenant_fields(s, ctx, t, id, x, true).await?;
            invalid_all(bad)?;
            self.store_tenant_fields(s, ctx, t, id, &x).await?;
            told = Some(x.told).filter(|t| !t.is_empty());
        }
        let done = (state.clone(), told.as_ref());
        self.trail(&s.tx, ctx, t, id, "create", None, done.0, done.1)
            .await?;
        let ev = automations::WriteEvent {
            created: true,
            fields: rec
                .keys()
                .chain(told.iter().flat_map(|t| t.keys()))
                .cloned()
                .collect(),
            from: None,
            to: state,
            command: None,
        };
        self.plan_on_write(s, ctx, t, &ev, &rec).await?;
        let w = crate::cascade::Trigger {
            command: None,
            ev: &ev,
            before: None,
            rec: &rec,
        };
        self.cascade(s, ctx, t, w).await?;
        self.mask_answer(s, ctx, t, rec).await
    }

    /// Reads and locks a record the caller can see; anything else is "not found" (ADR 024: 404 = not visible).
    pub(crate) async fn locked(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Record, KernelError> {
        let view = self.residual(s, ctx, t, "view")?;
        if view == Residual::Never {
            return Err(KernelError::NotFound);
        }
        let rows =
            s.tx.query(&query::select_by_id_for_update(t, ctx.tenant, id, &view)?)
                .await?;
        db::decode(t, rows.first().ok_or(KernelError::NotFound)?)
    }

    /// A visible record the access rules do not let the caller change: forbidden (403), not "not found".
    pub(crate) async fn may_edit(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        edit: &Residual,
    ) -> Result<(), KernelError> {
        let ok = match edit {
            Residual::Always => true,
            Residual::Never => false,
            Residual::Conditional(_) => !s
                .tx
                .query(&query::exists_by_id(t, ctx.tenant, id, edit)?)
                .await?
                .is_empty(),
        };
        if ok {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        }
    }

    pub(crate) async fn k_update(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
    ) -> Result<Record, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_update(s, ctx, entity, id, fields.clone())
            .await)
    }

    pub(crate) async fn s_update(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
    ) -> Result<Record, KernelError> {
        self.s_update_as(s, ctx, entity, id, fields, Record::new())
            .await
    }

    /// [`Kernel::s_update_as`] in its own unit of work, for tests of a port's writes.
    #[cfg(test)]
    pub(crate) async fn k_update_as(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
        port: Record,
    ) -> Result<Record, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_update_as(s, ctx, entity, id, fields.clone(), port.clone())
            .await)
    }

    /// An update that also sets `port`: values of columns only a port writes (a file's metadata, kernel `files`).
    /// They pass every check a written field does (update fields, masks, read-only state, locks, edit), are never
    /// typed by the caller, and are written as kernel-set values.
    pub(crate) async fn s_update_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        mut fields: Record,
        port: Record,
    ) -> Result<Record, KernelError> {
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        // Every field refusal of the update at once (422, planning step 5), before the record is read.
        let x = crate::tenant_fields::take(t, &mut fields).filter(|x| !x.vals.is_empty());
        let mut bad = self.json_refusals(t, &fields);
        bad.extend(subjects_fixed(t, &fields));
        bad.extend(crate::lifecycle::variants_fixed(t, &fields));
        // A plain update says which version it was computed from (GT13): no blind overwrite of a newer row.
        let (expected, typed) = match integrity::take_version(t, &mut fields) {
            Ok(v) => (v, true),
            Err(KernelError::Invalid(r)) => {
                bad.push(r);
                (None, false)
            }
            Err(e) => return Err(e),
        };
        // A blueprint may close the list of fields a plain update sets (the rest change through commands).
        if let Some(allowed) = &t.update_fields {
            bad.extend(
                fields
                    .keys()
                    .chain(port.keys())
                    .filter(|f| !allowed.contains(f))
                    .map(|f| Reason::new("field.not_updatable").with("field", f.as_str())),
            );
        }
        bad.extend(query::field_refusals(t, &fields, false));
        if typed {
            keep(&mut bad, integrity::version_required(t, expected))?;
        }
        // Before the row itself: the record it follows (ADR 046).
        self.hold_sources(s, ctx, t, id.0, &fields).await?;
        // A tenant's fields are judged on the row as it is stored (ADR 038), and refused with the others.
        // A guardian edit also reaches their child's row read as a summary only (f-guardian-child).
        let cur = match (&x, bad.is_empty()) {
            (Some(_), false) => self
                .current_for_update(s, ctx, t, id.0, expected, &fields)
                .await
                .ok(),
            (_, true) => Some(
                self.current_for_update(s, ctx, t, id.0, expected, &fields)
                    .await?,
            ),
            (None, false) => None,
        };
        let mut beside: Option<Checked> = None;
        if let (Some(x), Some(_)) = (&x, &cur) {
            let (x, more) = self.check_tenant_fields(s, ctx, t, id.0, x, false).await?;
            bad.extend(more);
            beside = Some(x);
        }
        invalid_all(bad)?;
        let (cur, summary_read) = cur.ok_or(KernelError::Db("a row read twice".into()))?;
        // What the write sets: the caller's fields and the port's values, checked alike from here on.
        let mut fields_all = fields.clone();
        fields_all.extend(port.iter().map(|(k, v)| (k.clone(), v.clone())));
        // Fields the caller may not see are neither written nor checked for them: one refusal whatever they hold,
        // before the state, locks and rules read them (ADR 004 field masks).
        let mut touched = crate::masks::update_touches(t, &fields_all);
        touched.extend(self.dependent_reads(t, &fields_all.keys().map(String::as_str).collect())?);
        // A person sees (and so may write) their own `self_view` fields (G6 self edit); anything else needs
        // `view_internal`.
        let list: Vec<&str> = touched.iter().copied().collect();
        if !touched.is_empty() && !self.own_fields_shown(s, ctx, t, id.0, &list).await? {
            crate::masks::refuse_hidden(self.internal_shown(s, ctx, t, id.0).await?, touched)?;
        }
        if summary_read {
            crate::self_edit::refuse_unread(t, &fields_all)?;
        }
        // Internal fields of related records its locks and rules read (`related.<rel>.<field>`), on the row before
        // and as written: the same refusal, before they read them.
        let mut after = cur.clone();
        after.extend(fields_all.iter().map(|(k, v)| (k.clone(), v.clone())));
        for row in [&*cur, &after] {
            let hidden = self
                .related_hidden(s, ctx, t, row, crate::masks::update_srcs(t))
                .await?;
            crate::masks::refuse_hidden(false, hidden)?;
        }
        // A record in a read-only state keeps its fields; only commands declared from that state run (409).
        if let Some((lc, _)) = t.lifecycle_of(&cur)?
            && let Some(st) = text_of(&cur, &lc.field)
            && lc.read_only.contains(&st)
        {
            return Err(KernelError::Refused(
                refused("lifecycle.read_only")
                    .with("entity", t.name)
                    .with("state", st.as_str()),
            ));
        }
        self.check_refs(s, ctx, t, Some(&cur), &fields, false)
            .await?;
        // Form rules (ADR 033): hidden values cleared or refused, before the locks and the edit check see the fields.
        // They read the port's values too (no rule covers a file field), and what they clear is one of the fields
        // every check below, the write and its event see.
        let given = fields.clone();
        let rules = self.rules_of(s, ctx, t, Sends::Update(id.0)).await?;
        let own = OwnWrite::Row(id.0, &mut beside);
        self.rule_write(
            s,
            ctx,
            (t, &rules),
            Some(&cur),
            &given,
            &mut fields_all,
            own,
        )
        .await?
        .map_or(Ok(()), Err)?;
        invalid_all(beside.as_ref().map_or(vec![], Checked::unanswered))?;
        fields = fields_all.clone();
        fields.retain(|k, _| !port.contains_key(k));
        // The server's own copies do not decide whether the caller may write (`self_update`); one that lands in a field
        // the caller could send does.
        let mut sent = fields_all.clone();
        sent.retain(|k, _| !t.sources.values().any(|x| x.locked.contains(k)));
        sent.retain(|k, _| given.contains_key(k) || !crate::follows::copies(t, k));
        let mut change = (None, None);
        if let Some(lc) = &t.lifecycle
            && let Some(v) = fields.get(&lc.field)
        {
            let Value::Text(to) = v else {
                return Err(KernelError::Invalid(
                    Reason::new("field.wrong_type")
                        .with("field", lc.field.as_str())
                        .with("expected", "text"),
                ));
            };
            let from =
                Self::check_transition(t, ctx, &cur, to, None, "lifecycle.transition_not_allowed")?;
            if from != *to {
                change = (Some(from), Some(to.clone()));
            }
        }
        // Field locks hold for every writer (GD15): 409 before the access check, like any state refusal.
        let changed = command::changed(&cur, &fields_all);
        if !changed.is_empty() && !t.locks.is_empty() {
            let env = self
                .env(s, ctx, t, &cur, t.locks.iter().map(|l| l.when.as_str()))
                .await?;
            command::check_locks(&t.locks, &changed, &command::later(&cur, &fields_all), &env)?;
        }
        // A membership a user changes is within their reach before and after the change (kernel `reach`).
        self.check_membership_write(s, ctx, t, &cur).await?;
        let mut after = cur.clone();
        after.extend(fields_all.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.check_children_count(t, &after)?;
        crate::identity::ends_at_unchanged(t, &cur, &after)?;
        self.check_membership_write(s, ctx, t, &after).await?;
        // A write that changes nothing is judged by what it sends.
        let sends: std::collections::BTreeSet<&str> = match changed.is_empty() {
            true => (fields_all.keys().map(String::as_str))
                .filter(|f| *f != manifest::VERSION)
                .collect(),
            false => changed.clone(),
        };
        let act = crate::doers::Act::Update(&sends);
        let edit = self.edit_residual(s, ctx, t, act, &cur)?;
        // G6 self edit: the row's own person may set its `self_update` fields (and only those) without `edit`.
        // A tenant's field is one of them only where its definition says that the person answers it (ADR 038).
        let own = match &beside {
            Some(x) if x.for_the_person() => Some(self.own_person_rows(s, ctx, t)?),
            _ => None,
        };
        let edit = match (&beside, own) {
            (Some(_), None) => edit,
            (_, Some(own)) if sent.is_empty() => crate::access::either(edit, own),
            (_, own) => {
                // An answer the form rules clear (ADR 033), not one the caller sent: cleared for the person as for
                // staff, whether or not the agency opens it to them (it closes all the same).
                let cleared: Vec<&str> = (sent.iter())
                    .filter(|(k, v)| !given.contains_key(*k) && **v == Value::Null)
                    .map(|(k, _)| k.as_str())
                    .collect();
                let outgrown = self.outgrown(s, ctx, t, &cur, &after, &given).await?;
                // Beside such a field, only on the caller's own record: a guardian's grant on their child's never adds it.
                let base = match own {
                    Some(_) => Residual::Never,
                    None => edit.clone(),
                };
                let theirs = self
                    .update_residual(
                        s,
                        ctx,
                        t,
                        &sent,
                        crate::self_edit::SelfWrite::Plain {
                            cleared: &cleared,
                            outgrown: &outgrown,
                        },
                        base,
                    )
                    .await?;
                match own {
                    Some(own) => crate::access::either(edit, crate::access::both(theirs, own)),
                    None => theirs,
                }
            }
        };
        // The agency's own list of who changes these fields of such a record (`access.doers`).
        let by = (t.doers.as_ref()).map_or_else(Default::default, |d| d.of_fields(&changed));
        let edit = self.done_by_listed(s, ctx, t, ("edit", &by), &cur, edit)?;
        self.may_edit(s, ctx, t, id.0, &edit).await?;
        self.check_set_by(s, ctx, t, Some(&cur), &fields_all)
            .await?;
        self.check_values_from(s, ctx, t, Some(&cur), &fields_all)
            .await?;
        // ADR 031 decision 6: a port's file write leaves which file went and which came (digests, never bytes).
        // ... and an added field which code was set or cleared, never its value (ADR 038).
        let mut noted = port_digests(&cur, &port).unwrap_or_default();
        let added = beside.as_ref().map(|x| x.told.clone()).unwrap_or_default();
        noted.extend(added.clone());
        let rec = self
            .apply(s, ctx, t, &cur, &fields, &port, beside.is_some(), &edit)
            .await?;
        if let Some(x) = &beside {
            self.store_tenant_fields(s, ctx, t, id.0, x).await?;
        }
        // A `ref_covers` reference stays in its target's branch: after the edit right and the write's own reach
        // check, so a unit outside the caller's reach answers like any such write (the refusal rolls it back).
        self.check_ref_covers(s, ctx, t, &rec, &fields).await?;
        self.trail_change(
            &s.tx,
            ctx,
            t,
            id.0,
            "update",
            change.0.clone(),
            change.1.clone(),
            Some(&noted).filter(|n| !n.is_empty()),
            Some((&cur, &rec)),
        )
        .await?;
        let mut ev = automations::WriteEvent {
            created: false,
            fields: crate::files::touched(t, &fields, &port)
                .into_iter()
                .chain(crate::coded::recoded(t, &cur, &rec))
                .chain(crate::clears::emptied(t, &cur, &rec))
                .collect(),
            from: change.0,
            to: change.1,
            command: None,
        };
        ev.fields.extend(added.into_keys());
        self.plan_on_write(s, ctx, t, &ev, &rec).await?;
        let w = crate::cascade::Trigger {
            command: None,
            ev: &ev,
            before: Some(&cur),
            rec: &rec,
        };
        self.cascade(s, ctx, t, w).await?;
        if summary_read {
            // The answer is the record as they read it: the summary and the `guardian_view` fields.
            return self.s_get_in(s, ctx, entity, id, false).await;
        }
        self.mask_answer(s, ctx, t, rec).await
    }

    /// One unit of work: every write in one transaction, in order; the first error undoes them all.
    pub(crate) async fn k_batch(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> Result<Vec<Record>, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_batch(s, ctx, writes.clone())
            .await)
    }

    /// The same unit of work, always rolled back: every check runs on the real rows (RLS included), nothing stays.
    pub(crate) async fn k_dry_run(
        &self,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> Result<Vec<Record>, KernelError> {
        unit!(self, ctx, false, |s| self
            .s_batch(s, ctx, writes.clone())
            .await)
    }

    /// The writes of a unit of work, in order. A refused write (422 or 409) does not hide the ones after it: each
    /// write runs under a savepoint, a refused one is rolled back to it and the next ones still run, and every
    /// refusal of every write is answered at once, each tagged with its write's position (`write`, from 0; planning
    /// step 5). Any other error (404, 403, a contended or broken transaction) ends the batch at once, unless
    /// refusals came before it (then it may follow from them, and the refusals are the answer). Nothing is kept
    /// unless every write passes: the unit of work rolls back on any error.
    pub(crate) async fn s_batch(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        writes: Vec<Write>,
    ) -> Result<Vec<Record>, KernelError> {
        // The people `Write::Person` brought in, by the name the batch gives them: later writes get the minted id.
        let mut people: Vec<(Uuid, Uuid)> = vec![];
        if writes.len() < 2 {
            let mut out = Vec::with_capacity(writes.len());
            for w in writes {
                out.push(self.s_write_named(s, ctx, w, &mut people).await?);
            }
            return Ok(out);
        }
        let mut out = Vec::with_capacity(writes.len());
        let mut refusals: Vec<(bool, Reason)> = vec![];
        for (i, w) in writes.into_iter().enumerate() {
            s.tx.batch_savepoint().await?;
            match self.s_write_named(s, ctx, w, &mut people).await {
                Ok(r) => {
                    s.tx.release_batch_savepoint().await?;
                    out.push(r);
                }
                Err(e @ (KernelError::Invalid(_) | KernelError::Refused(_))) => {
                    s.tx.rollback_to_batch_savepoint().await?;
                    let (invalid, r) = match e {
                        KernelError::Invalid(r) => (true, r),
                        KernelError::Refused(r) => (false, r),
                        _ => unreachable!("matched above"),
                    };
                    refusals.extend(r.each().into_iter().map(|x| (invalid, x.with("write", i))));
                }
                Err(e) if refusals.is_empty() => return Err(e),
                Err(_) => break,
            }
        }
        let Some((invalid, _)) = refusals.first().cloned() else {
            return Ok(out);
        };
        let all = Reason::gather(refusals.into_iter().map(|(_, r)| r))
            .ok_or(KernelError::Db("refusals vanished".into()))?;
        Err(if invalid {
            KernelError::Invalid(all)
        } else {
            KernelError::Refused(all)
        })
    }

    /// One write of a batch, with the names of the people brought in before it replaced by their minted ids.
    async fn s_write_named(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        mut w: Write,
        people: &mut Vec<(Uuid, Uuid)>,
    ) -> Result<Record, KernelError> {
        crate::identity::name_people(&mut w, people);
        if let Write::Person {
            entity,
            fields,
            actor,
            unit,
        } = w
        {
            let (record, person) = self.s_person(s, ctx, &entity, fields, unit).await?;
            people.push((actor, person.0));
            return Ok(record);
        }
        self.s_write(s, ctx, w).await
    }

    async fn s_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        w: Write,
    ) -> Result<Record, KernelError> {
        match w {
            Write::Create { entity, fields } => self.s_create(s, ctx, &entity, fields).await,
            Write::Update { entity, id, fields } => {
                self.s_update(s, ctx, &entity, id, fields).await
            }
            Write::Command {
                entity,
                id,
                command,
                inputs,
                fields,
            } => {
                self.s_command(s, ctx, &entity, id, &command, inputs, fields)
                    .await
            }
            Write::Deliver(intent) => self.s_deliver(s, ctx, *intent).await,
            Write::Timer(job) => self.s_plan_timer(s, ctx, &job).await,
            Write::File { at, name, bytes } => {
                let m = self.s_put_file(s, ctx, &at, &name, &bytes).await?;
                Ok(Record::from([
                    ("name".to_string(), Value::Text(m.name)),
                    ("type".to_string(), Value::Text(m.kind)),
                    ("size".to_string(), Value::Int(m.size)),
                    ("sha256".to_string(), Value::Text(m.sha256)),
                ]))
            }
            Write::Person {
                entity,
                fields,
                unit,
                ..
            } => Ok(self.s_person(s, ctx, &entity, fields, unit).await?.0),
        }
    }
}

impl Records for Kernel {
    async fn list(&self, ctx: &RequestCtx, entity: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        Ok(self.k_list(ctx, entity, q).await?)
    }
    async fn get(&self, ctx: &RequestCtx, entity: &str, id: RecordId) -> PortResult<Record> {
        Ok(self.k_get(ctx, entity, id).await?)
    }
    async fn create(&self, ctx: &RequestCtx, entity: &str, fields: Record) -> PortResult<Record> {
        Ok(self.k_create(ctx, entity, fields).await?)
    }
    async fn update(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        fields: Record,
    ) -> PortResult<Record> {
        Ok(self.k_update(ctx, entity, id, fields).await?)
    }
    async fn command(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        command: &str,
        inputs: Record,
        fields: Record,
    ) -> PortResult<Record> {
        Ok(self
            .k_command(ctx, entity, id, command, inputs, fields)
            .await?)
    }
    async fn batch(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        Ok(self.k_batch(ctx, writes).await?)
    }
    async fn dry_run(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        Ok(self.k_dry_run(ctx, writes).await?)
    }
}

/// The trail inputs of a port's file write: `<field>_from` and `<field>_to`, the digest the field held before and the
/// one it holds after (a put has no `_from`, a delete no `_to`); `None` when the write sets no file.
fn port_digests(before: &Record, port: &Record) -> Option<Record> {
    let sha = |v: Option<&Value>| match v {
        Some(Value::Json(j)) => j.get("sha256").and_then(|s| s.as_str()).map(str::to_string),
        _ => None,
    };
    let mut out = Record::new();
    for (k, v) in port {
        if let Some(d) = sha(before.get(k)) {
            out.insert(format!("{k}_from"), Value::Text(d));
        }
        if let Some(d) = sha(Some(v)) {
            out.insert(format!("{k}_to"), Value::Text(d));
        }
    }
    (!out.is_empty()).then_some(out)
}
