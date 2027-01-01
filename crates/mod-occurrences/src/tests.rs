//! Module tests against an in-memory `Records` fake. The real kernel path is tested in the kernel crate.
use std::sync::Mutex;

use adapter_video::{NoVideo, StubVideoRooms};
use kernel_api::{ActorId, TenantId, TimeDelta, Write};

use super::*;

/// Fake store: one tenant's records, no access rules. Enough to test the module's own logic.
#[derive(Default)]
struct Fake {
    rows: Mutex<Vec<Record>>,
    /// The video rooms (`ROOMS`), a table of their own.
    rooms: Mutex<Vec<Record>>,
    refuse_create: bool,
    /// Who takes part in the other mode only (`individuals`).
    remote: Option<Uuid>,
}

/// Declared defaults and the pack overlay, as the kernel would resolve them for a tenant without its own values.
struct Defaults;

impl Settings for Defaults {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        key: kernel_api::ConfigKey,
        _: &kernel_api::targets::Targets,
    ) -> PortResult<serde_json::Value> {
        let m = manifest::tutoring();
        m.pack_config
            .get(key.0)
            .or_else(|| m.key(key.0).map(|d| &d.default))
            .cloned()
            .ok_or_else(|| PortError::Internal(format!("{} is not declared", key.0)))
    }

    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: kernel_api::ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.setting(ctx, key).await
    }
}

/// Whoever reads the holidays: there are none here.
fn me(tenant: kernel_api::TenantId) -> RequestCtx {
    let a = kernel_api::ActorId(Uuid::nil());
    RequestCtx {
        tenant,
        actor: a,
        subject: a,
        cause: kernel_api::Cause::Flow,
    }
}

impl Records for Fake {
    async fn list(&self, _: &RequestCtx, entity: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        if [crate::periods::ENTITY, crate::holidays::PROFILES].contains(&entity) {
            return Ok(vec![]);
        }
        if entity == ROOMS {
            return Ok(self.rooms.lock().unwrap().clone());
        }
        if entity == "individuals" {
            let who = &q.filters[0].value;
            let modes = Value::Json(serde_json::json!(["remote"]));
            let there = self.remote.filter(|r| *who == Value::Uuid(*r));
            return Ok(there
                .map(|_| Record::from([("modes".to_string(), modes)]))
                .into_iter()
                .collect());
        }
        let rows = self.rows.lock().unwrap();
        let before = match &q.filters[0].value {
            Value::Time(t) => *t,
            _ => panic!("module filters on time"),
        };
        let mut v: Vec<Record> = rows
            .iter()
            .filter(|r| read::time(r, "starts_at").unwrap() < before)
            .cloned()
            .collect();
        v.sort_by_key(|r| std::cmp::Reverse(read::time(r, "starts_at").unwrap()));
        v.truncate(q.limit.unwrap_or(50) as usize);
        Ok(v)
    }
    async fn get(&self, _: &RequestCtx, _: &str, id: RecordId) -> PortResult<Record> {
        let rows = self.rows.lock().unwrap();
        rows.iter()
            .find(|r| read::uuid(r, "id").unwrap() == id.0)
            .cloned()
            .ok_or(PortError::NotFound)
    }
    async fn create(&self, _: &RequestCtx, entity: &str, fields: Record) -> PortResult<Record> {
        if self.refuse_create {
            return Err(PortError::Forbidden);
        }
        if entity == ROOMS {
            self.rooms.lock().unwrap().push(fields.clone());
            return Ok(fields);
        }
        assert!(
            !fields.contains_key("tenant_id"),
            "modules never stamp the tenant"
        );
        // Like the kernel: a record created without its lifecycle field starts in the initial state.
        let mut fields = fields;
        let lc = bp().lifecycle.clone().expect("lifecycle");
        fields.entry(lc.field).or_insert(Value::Text(lc.initial));
        fields.insert(manifest::VERSION.into(), Value::Int(1));
        self.rows.lock().unwrap().push(fields.clone());
        Ok(fields)
    }
    async fn update(
        &self,
        _: &RequestCtx,
        _: &str,
        id: RecordId,
        fields: Record,
    ) -> PortResult<Record> {
        let mut rows = self.rows.lock().unwrap();
        let r = rows
            .iter_mut()
            .find(|r| read::uuid(r, "id").unwrap() == id.0)
            .ok_or(PortError::NotFound)?;
        // Like the kernel: the version the update was computed from must be the stored one.
        let mut fields = fields;
        let cur = read::int(r, manifest::VERSION)?;
        match fields.remove(manifest::VERSION) {
            Some(Value::Int(v)) if v == cur => {}
            Some(_) => return Err(PortError::refused("record.stale")),
            None => return Err(PortError::invalid("record.version_required")),
        }
        r.extend(fields);
        r.insert(manifest::VERSION.into(), Value::Int(cur + 1));
        Ok(r.clone())
    }
    async fn command(
        &self,
        _: &RequestCtx,
        _: &str,
        _: RecordId,
        _: &str,
        _: Record,
        _: Record,
    ) -> PortResult<Record> {
        Err(PortError::Forbidden)
    }
    async fn dry_run(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        let before = self.rows.lock().unwrap().clone();
        let r = self.batch(ctx, writes).await;
        *self.rows.lock().unwrap() = before;
        r
    }
    async fn batch(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        let before = self.rows.lock().unwrap().clone();
        let mut out = vec![];
        for w in writes {
            let r = match w {
                Write::Create { entity, fields } => self.create(ctx, &entity, fields).await,
                Write::Update { entity, id, fields } => self.update(ctx, &entity, id, fields).await,
                Write::Command {
                    entity,
                    id,
                    command,
                    inputs,
                    fields,
                } => {
                    self.command(ctx, &entity, id, &command, inputs, fields)
                        .await
                }
                Write::Deliver(_) | Write::Timer(_) | Write::Person { .. } | Write::File { .. } => {
                    Ok(Record::new())
                }
            };
            match r {
                Ok(r) => out.push(r),
                Err(e) => {
                    *self.rows.lock().unwrap() = before;
                    return Err(e);
                }
            }
        }
        Ok(out)
    }
}

fn bp() -> std::sync::Arc<manifest::Blueprint> {
    std::sync::Arc::new(
        manifest::tutoring()
            .blueprint("occurrence")
            .unwrap()
            .clone(),
    )
}

fn ctx() -> RequestCtx {
    RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()))
}

fn new_occ(online: bool, start: DateTime<Utc>) -> NewOccurrence {
    NewOccurrence {
        site_id: Uuid::new_v4(),
        provider_id: Uuid::new_v4(),
        beneficiary_id: Some(Uuid::new_v4()),
        substitute_id: None,
        classroom_id: None,
        title: "Maths".into(),
        starts_at: start,
        ends_at: start + TimeDelta::hours(1),
        now: start,
        online,
        allow_closed_day: false,
        kind: None,
        parent_id: None,
        more: Default::default(),
    }
}

#[tokio::test]
async fn create_list_detail_update() {
    let m = Occurrences::new(Fake::default(), StubVideoRooms::new(), Defaults, bp(), me);
    let c = ctx();
    let t0 = Utc::now();
    let a = m
        .create(&c, new_occ(false, t0 - TimeDelta::days(2)))
        .await
        .unwrap();
    let b = m
        .create(&c, new_occ(true, t0 - TimeDelta::days(1)))
        .await
        .unwrap();
    // The room's link is a record of its own (G11), never a field of the occurrence.
    let rooms = m
        .records
        .list(&crate::flow(&c), crate::ROOMS, Default::default())
        .await
        .unwrap();
    assert_eq!(
        rooms.len(),
        1,
        "one room, for the online occurrence only: {rooms:?}"
    );
    assert_eq!(rooms[0].get("occurrence_id"), Some(&Value::Uuid(b.id.0)));
    assert!(
        matches!(rooms[0].get("join_url"), Some(Value::Text(u)) if u.starts_with("https://video.invalid/")),
        "the room opened for an online occurrence is stored: {rooms:?}"
    );
    assert_eq!(a.status, "planned");

    let list = m.list(&c, t0, 10).await.unwrap();
    assert_eq!(
        list.iter().map(|o| o.id).collect::<Vec<_>>(),
        vec![b.id, a.id]
    );
    assert_eq!(m.detail(&c, a.id).await.unwrap(), a);

    let patch = OccurrencePatch {
        status: Some("done".into()),
        version: Some(a.version),
        ..Default::default()
    };
    let done = m.update(&c, a.id, patch).await.unwrap();
    assert_eq!(
        (done.status.as_str(), done.version),
        ("done", a.version + 1)
    );
    let patch = OccurrencePatch {
        ends_at: Some(t0 + TimeDelta::days(1)),
        version: Some(done.version),
        ..Default::default()
    };
    assert!(m.update(&c, a.id, patch).await.unwrap().ends_at > a.ends_at);
    // The patch passes the version it was given: an older one is the kernel's `record.stale`.
    let stale = OccurrencePatch {
        title: Some("again".into()),
        version: Some(a.version),
        ..Default::default()
    };
    assert!(
        matches!(m.update(&c, a.id, stale).await, Err(PortError::Refused(r)) if r.code == "record.stale")
    );
}

#[tokio::test]
async fn validation() {
    let m = Occurrences::new(Fake::default(), NoVideo, Defaults, bp(), me);
    let c = ctx();
    let mut bad = new_occ(false, Utc::now());
    bad.ends_at = bad.starts_at;
    assert!(matches!(
        m.create(&c, bad).await,
        Err(PortError::Invalid(_))
    ));
    let mut bad = new_occ(false, Utc::now());
    bad.title = "  ".into();
    assert!(matches!(
        m.create(&c, bad).await,
        Err(PortError::Invalid(_))
    ));
    // Online without a video capability is refused by the adapter, not by the module.
    assert!(matches!(
        m.create(&c, new_occ(true, Utc::now())).await,
        Err(PortError::Unavailable(_))
    ));

    let ok = m.create(&c, new_occ(false, Utc::now())).await.unwrap();
    let p = OccurrencePatch {
        status: Some("lost".into()),
        ..Default::default()
    };
    assert!(matches!(
        m.update(&c, ok.id, p).await,
        Err(PortError::Invalid(_))
    ));
    assert!(matches!(
        m.update(&c, ok.id, OccurrencePatch::default()).await,
        Err(PortError::Invalid(_))
    ));
    // An end before the start on update is the blueprint's record rule, refused by the kernel for every writer
    // (kernel test `record_rules_hold_for_every_writer`), not by this module.
}

#[tokio::test]
async fn refused_create_closes_the_room() {
    let video = StubVideoRooms::new();
    let fake = Fake {
        refuse_create: true,
        ..Default::default()
    };
    let c = ctx();
    let m = Occurrences::new(fake, &video, Defaults, bp(), me);
    assert_eq!(
        m.create(&c, new_occ(true, Utc::now())).await,
        Err(PortError::Forbidden)
    );
    assert_eq!(video.open_count(&c), 0);
}

/// The series edit's row flag (`series::edit_scopes`) for each combination of rights, a future and a past row, and
/// a row outside any series; no database. "All" needs edit on the row as well as on the series (a series-wide edit
/// starts from a row the caller may change: the edit checks the same).
#[test]
fn edit_scopes_follow_the_rights_on_the_row_and_its_series() {
    use series::{EditRights, EditScope, edit_scopes};
    let now: DateTime<Utc> = "2027-01-13T10:00:00Z".parse().unwrap();
    let floor = Some(now - TimeDelta::days(7));
    let row = |start: DateTime<Utc>, in_series: bool| Occurrence {
        id: RecordId(Uuid::now_v7()),
        site_id: Uuid::nil(),
        provider_id: Uuid::nil(),
        beneficiary_id: Some(Uuid::nil()),
        substitute_id: None,
        status: "planned".into(),
        title: "Maths".into(),
        starts_at: start,
        ends_at: start + TimeDelta::hours(1),
        series_id: in_series.then(Uuid::now_v7),
        original_start: in_series.then_some(start),
        time_zone: None,
        overridden: false,
        closed_day_allowed: false,
        kind: None,
        parent_id: None,
        classroom_id: None,
        version: 1,
    };
    let rights = |occurrence, series, split| EditRights {
        occurrence,
        series,
        split,
    };
    let (ahead, past) = (now + TimeDelta::days(5), now - TimeDelta::days(30));
    use EditScope::*;
    for (o, r, f, want) in [
        (
            row(ahead, true),
            rights(true, true, true),
            floor,
            vec![This, Following, All],
        ),
        (
            row(ahead, true),
            rights(true, true, false),
            floor,
            vec![This, All],
        ),
        (
            row(ahead, true),
            rights(true, false, true),
            floor,
            vec![This],
        ),
        // May edit the series but not this row: no scope at all, "all" included.
        (row(ahead, true), rights(false, true, true), floor, vec![]),
        (
            row(ahead, true),
            rights(true, true, true),
            None,
            vec![Following, All],
        ),
        (row(past, true), rights(true, true, true), floor, vec![All]),
        (row(past, true), rights(false, true, true), floor, vec![]),
        (row(ahead, false), rights(true, true, true), floor, vec![]),
    ] {
        assert_eq!(
            edit_scopes(&o, r, now, f),
            want,
            "{r:?} {} {f:?}",
            o.starts_at
        );
    }
}

/// The declared defaults, for an agency that asks the mode of the people of a tutorial.
struct AsksModes;

impl Settings for AsksModes {
    async fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: kernel_api::ConfigKey,
        t: &kernel_api::targets::Targets,
    ) -> PortResult<serde_json::Value> {
        match key.0 {
            "occurrence.needs_person_mode" => Ok(serde_json::json!(["tutorial"])),
            _ => Defaults.setting_for(ctx, key, t).await,
        }
    }

    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: kernel_api::ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.setting(ctx, key).await
    }
}

/// Who stands in for the tutor takes part in the session's mode too, named when it is planned or later.
#[tokio::test]
async fn a_substitute_takes_part_in_the_mode_of_the_session() {
    let who = Uuid::new_v4();
    let store = Fake {
        remote: Some(who),
        ..Fake::default()
    };
    let m = Occurrences::new(store, NoVideo, AsksModes, bp(), me)
        .with_commitments(manifest::tutoring())
        .unwrap();
    let c = ctx();
    let told = |r: PortResult<Occurrence>, what: &str| match r {
        Err(PortError::Refused(r)) => {
            assert_eq!(r.code, "occurrence.person_mode", "{what}");
            assert_eq!(r.params["field"], "substitute_id", "{what}");
        }
        r => panic!("{what}: {r:?}"),
    };
    // The kernel fills in the blueprint's defaults; this store does not.
    let planned = |substitute_id| NewOccurrence {
        substitute_id,
        kind: Some("tutorial".into()),
        more: NewDetails {
            delivery_mode: Some("in_person".into()),
            ..Default::default()
        },
        ..new_occ(false, Utc::now())
    };
    told(
        m.create(&c, planned(Some(who))).await,
        "PLANNED WITH A SUBSTITUTE OF THE OTHER MODE",
    );
    let o = m.create(&c, planned(None)).await.unwrap();
    let stands_in = |who| OccurrencePatch {
        substitute_id: Some(Some(who)),
        version: Some(o.version),
        ..Default::default()
    };
    told(
        m.update(&c, o.id, stands_in(who)).await,
        "A SUBSTITUTE OF THE OTHER MODE IS NAMED LATER",
    );
    // Whoever's own write would be refused hears that, not the mode.
    let stale = OccurrencePatch {
        version: Some(o.version + 1),
        ..stands_in(who)
    };
    assert!(
        matches!(m.update(&c, o.id, stale).await, Err(PortError::Refused(r)) if r.code == "record.stale"),
        "THE MODE IS TOLD BEFORE THE WRITE'S OWN REFUSAL"
    );
    let other = Uuid::new_v4();
    let now = m.update(&c, o.id, stands_in(other)).await.unwrap();
    assert_eq!(now.substitute_id, Some(other));
}
/// A stage reads a count by its rows' own fields; one that asks more of them is refused, not read without that part.
#[test]
fn a_stage_reads_plain_counts_only() {
    let plain = |more: serde_json::Value| {
        let mut c = serde_json::json!({ "name": "n", "entity": "engagement", "by": "provider_id", "label": "l" });
        c.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        crate::targets::plain(&serde_json::from_value(c).expect("a count"))
    };
    assert!(plain(
        serde_json::json!({ "on": "actor_id", "where": { "status": ["active"] } })
    ));
    for more in [
        serde_json::json!({ "from_today": "starts_at" }),
        serde_json::json!({ "in_span": { "field": "starts_at", "span": "this_school_year" } }),
        serde_json::json!({ "within": "org_unit_ids" }),
        serde_json::json!({ "at_least": { "slots": 1 } }),
        serde_json::json!({ "where": { "status": ["active", null] } }),
        serde_json::json!({ "through": { "entity": "membership", "by": "actor_id", "list": "children" } }),
    ] {
        assert!(
            !plain(more.clone()),
            "A COUNT IS READ WITHOUT A PART: {more}"
        );
    }
}
