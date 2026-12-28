//! A guardian adds their own child (f-guardian-child, kernel `identity::children`, `POST /v1/children`) over HTTP on
//! the tutoring pack: a parent adds a learner of their site, who is listed in their parent membership and gets a
//! learner membership there; every refusal (someone else's membership, a role without guardian authority, acting
//! for someone, naming the actor, a record the parent's policies refuse, too many children, the pack's switch off)
//! leaves no actor, membership or record behind.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, PortError, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    /// The agency's root unit.
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    parent: Uuid,
    /// The parent's membership at site A, and its token.
    pm: Uuid,
    ptok: String,
    /// A tutor of site A (no guardian authority), and their membership.
    tutor: Uuid,
    tm: Uuid,
}

/// The tutoring pack with its config edited by `edit`.
fn pack(edit: impl Fn(&str) -> String) -> &'static manifest::Manifest {
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let t = if *p == "packs/tutoring/config.yaml" {
                edit(t)
            } else {
                t.to_string()
            };
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

async fn world(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let (parent, tutor) = (Uuid::new_v4(), Uuid::new_v4());
    let (pm, tm) = (Uuid::now_v7(), Uuid::now_v7());
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{}', '{pm}', '{parent}', '{site_a}', 'parent'), ('{}', '{tm}', '{tutor}', '{site_a}', 'tutor')",
        tenant.0, tenant.0
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let kernel = Arc::new(server::edge::widest_rates(man).into_iter().fold(
        db.kernel(clock.clone()).with_manifest(man),
        |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
    ));
    let s = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let ptok = s.auth.issue(tenant, ActorId(parent), 3600).unwrap();
    Some(W {
        s,
        db,
        tenant,
        net,
        site_a,
        site_b,
        parent,
        pm,
        ptok,
        tutor,
        tm,
    })
}

impl W {
    async fn one(&self, sql: &str) -> i64 {
        self.db.scalar(sql).await
    }
    /// Memberships, individuals, and children listed on the parent's membership: what a refusal must leave as is.
    async fn counts(&self) -> (i64, i64, i64) {
        let t = self.tenant.0;
        (
            self.one(&format!("SELECT count(*) FROM memberships WHERE tenant_id = '{t}'"))
                .await,
            self.one(&format!("SELECT count(*) FROM individuals WHERE tenant_id = '{t}'"))
                .await,
            self.one(&format!(
                "SELECT jsonb_array_length(children)::int8 FROM memberships WHERE tenant_id = '{t}' AND id = '{}'",
                self.pm
            ))
            .await,
        )
    }
    fn child(&self, site: Uuid, kind: &str) -> J {
        json!({ "site_id": site, "first_name": "Lea", "last_name": "Martin", "kind": kind })
    }
    async fn get(&self, tok: &str, path: &str) -> (StatusCode, J) {
        let req = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    async fn add(&self, tok: &str, membership: Uuid, fields: J) -> (StatusCode, J) {
        self.post(
            tok,
            json!({ "membership_id": membership, "entity": "individual", "fields": fields }),
        )
        .await
    }
    async fn post(&self, tok: &str, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method("POST")
            .uri("/v1/children")
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
}

#[tokio::test]
async fn a_parent_adds_a_learner_of_their_site_who_becomes_their_child() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(st, StatusCode::OK, "a parent adds their child: {j}");
    let child: Uuid = j["child"].as_str().unwrap().parse().unwrap();
    assert_ne!(child, w.parent);
    let t = w.tenant.0;
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM memberships WHERE tenant_id = '{t}' AND actor_id = '{child}' \
             AND role = 'learner' AND org_unit_id = '{}' AND scope = '[]' AND children = '[]'",
            w.site_a
        ))
        .await,
        1,
        "the child has one learner membership at the parent's site"
    );
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM memberships WHERE tenant_id = '{t}' AND id = '{}' AND children @> '[\"{child}\"]'",
            w.pm
        ))
        .await,
        1,
        "the parent's membership lists the child"
    );
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM individuals WHERE tenant_id = '{t}' AND actor_id = '{child}' AND kind = 'learner'"
        ))
        .await,
        1,
        "the child's record is the parent's create"
    );
    // Both membership writes are trailed as the parent's.
    let trail = w.db.trail(w.tenant, w.pm).await;
    assert!(
        trail.iter().any(|e| e.0 == "update" && e.1 == w.parent),
        "the parent's membership change is trailed as theirs: {trail:?}"
    );
    // The answer is the record as the parent sees it: their child's summary.
    assert_eq!(j["record"]["first_name"], "Lea");
    // A second child is listed next to the first. A value they set but do not read is not echoed back.
    let mut f = w.child(w.site_a, "learner");
    f["hours_target"] = json!(5);
    let (st, j) = w.add(&w.ptok, w.pm, f).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        j["record"]["hours_target"],
        J::Null,
        "the answer is the record as they read it: {j}"
    );
    assert_eq!(w.counts().await.2, 2, "a second child is listed too");
}

/// The child's address can be the parent's (SCR-MOBUI-068..070): the parent reads their own address on their own record
/// (`self_view`) and sends it with the child, which they then read on the child's record (`guardian_view`). The
/// kernel copies nothing itself: the values are the parent's to send, under their own create.
#[tokio::test]
async fn a_parent_gives_their_child_their_own_address() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let (t, me) = (w.tenant.0, Uuid::new_v4());
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, address_line, \
         postal_code, city) VALUES ('{t}', '{me}', '{}', 'Nora', 'Martin', 'guardian', '{}', '12 rue des Lilas', \
         '75011', 'Paris')",
        w.site_a, w.parent
    ))
    .await;
    let (st, mine) = w
        .get(&w.ptok, &format!("/v1/records/individual/{me}"))
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the parent reads their own record: {mine}"
    );
    let mut f = w.child(w.site_a, "learner");
    for k in ["address_line", "postal_code", "city"] {
        assert!(
            mine[k].is_string(),
            "the parent reads their own {k}: {mine}"
        );
        f[k] = mine[k].clone();
    }
    let (st, j) = w.add(&w.ptok, w.pm, f).await;
    assert_eq!(st, StatusCode::OK, "a parent adds their child: {j}");
    let id = j["record"]["id"].as_str().unwrap().to_string();
    let (st, child) = w
        .get(&w.ptok, &format!("/v1/records/individual/{id}"))
        .await;
    assert_eq!(st, StatusCode::OK, "the parent reads their child: {child}");
    for k in ["address_line", "postal_code", "city"] {
        assert_eq!(
            child[k], mine[k],
            "the child's {k} is the parent's own: {child}"
        );
    }
}

#[tokio::test]
async fn only_a_guardian_adds_a_child_for_themself_and_a_refusal_leaves_nothing() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let code = |j: &J| j["code"].as_str().unwrap_or_default().to_string();
    // Someone else's guardian membership, and an unknown one, answer alike. The other person is a parent of the same
    // site: only the membership being theirs tells them apart.
    let other = Uuid::new_v4();
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ('{}', '{}', '{other}', '{}', 'parent')",
        w.tenant.0,
        Uuid::now_v7(),
        w.site_a
    ))
    .await;
    let before = w.counts().await;
    let otok = w.s.auth.issue(w.tenant, ActorId(other), 3600).unwrap();
    let ttok = w.s.auth.issue(w.tenant, ActorId(w.tutor), 3600).unwrap();
    for (tok, m, why) in [
        (&otok, w.pm, "another parent's guardian membership"),
        (&w.ptok, Uuid::new_v4(), "an unknown membership"),
        (&ttok, w.tm, "a membership without guardian authority"),
    ] {
        let (st, j) = w.add(tok, m, w.child(w.site_a, "learner")).await;
        assert_eq!(
            (st, code(&j)),
            (StatusCode::FORBIDDEN, "identity.not_guardian".into()),
            "{why}"
        );
    }
    // The caller never names the child's actor.
    let mut f = w.child(w.site_a, "learner");
    f["actor_id"] = json!(Uuid::new_v4());
    let (st, j) = w.add(&w.ptok, w.pm, f).await;
    assert_eq!(
        (st, code(&j)),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "field.not_creatable".into()
        ),
        "a caller naming the actor"
    );
    // The parent's policies refuse the record: another kind, a site they do not see, a staff-only field. Nothing
    // of the child is left.
    let mut internal = w.child(w.site_a, "learner");
    internal["notes"] = json!("x");
    for (fields, want, why) in [
        (
            w.child(w.site_a, "tutor"),
            StatusCode::FORBIDDEN,
            "a child of another kind",
        ),
        (
            w.child(w.site_b, "learner"),
            StatusCode::NOT_FOUND,
            "a child at a site where they are no parent",
        ),
        (
            internal,
            StatusCode::FORBIDDEN,
            "a field the parent may not read",
        ),
    ] {
        let (st, j) = w.add(&w.ptok, w.pm, fields).await;
        assert_eq!(st, want, "{why}: {j}");
        assert_eq!(
            w.counts().await,
            before,
            "a refused record rolls the child back: {why}"
        );
    }
    // Acting for someone: no child in their name.
    let e =
        w.s.kernel
            .add_child(
                &RequestCtx::on_behalf(w.tenant, ActorId(w.parent), ActorId(w.tutor)),
                Some(w.pm),
                "individual",
                Default::default(),
            )
            .await
            .unwrap_err();
    assert_eq!(
        PortError::from(e).reason().code,
        "identity.not_guardian",
        "a guardian acting for someone adds no child"
    );
    assert_eq!(w.counts().await, before, "nothing is left by any refusal");
}

#[tokio::test]
async fn the_pack_turns_it_on_and_holds_the_children_limit() {
    let off = pack(|t| t.replacen("  identity.child_role: learner\n", "", 1));
    if let Some(w) = world(off).await {
        let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
        assert_eq!(
            (st, j["code"].clone()),
            (StatusCode::FORBIDDEN, json!("identity.not_member")),
            "a pack that names no child role adds no children"
        );
    }
    let one = pack(|t| {
        t.replacen(
            "  identity.child_role: learner\n",
            "  identity.child_role: learner\n  records.membership_children_max: 1\n",
            1,
        )
    });
    let Some(w) = world(one).await else { return };
    let (st, _) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(st, StatusCode::OK);
    let before = w.counts().await;
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("membership.too_many_children")
        ),
        "a guardian membership lists at most records.membership_children_max children"
    );
    assert_eq!(w.counts().await, before);
}

#[tokio::test]
async fn an_ended_guardian_role_adds_no_child() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let t = w.tenant.0;
    // A live parent role elsewhere, so the caller is still a member and only the ended role is in question.
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{t}', '{}', '{}', '{}', 'parent')",
        Uuid::now_v7(),
        w.parent,
        w.site_b
    ))
    .await;
    let set_end = |when: &str| {
        format!(
            "UPDATE memberships SET ends_at = now() {when} WHERE tenant_id = '{t}' AND id = '{}'",
            w.pm
        )
    };
    w.db.exec(&set_end("- interval '1 hour'")).await;
    let before = w.counts().await;
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(
        (st, j["code"].as_str().unwrap_or_default()),
        (StatusCode::FORBIDDEN, "identity.not_guardian"),
        "a guardian whose role there has ended adds no child: {j}"
    );
    assert_eq!(
        w.counts().await,
        before,
        "an ended role's refusal leaves nothing"
    );
    w.db.exec(&set_end("+ interval '1 hour'")).await;
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a guardian role set to end later still adds a child: {j}"
    );
}

/// Adds at once each lock the guardian membership before listing the child: every child is listed, none lost.
#[tokio::test]
async fn adds_at_once_list_every_child() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let one = || w.add(&w.ptok, w.pm, w.child(w.site_a, "learner"));
    let (a, b, c, d) = tokio::join!(one(), one(), one(), one());
    for (st, j) in [a, b, c, d] {
        assert_eq!(st, StatusCode::OK, "each add at once: {j}");
    }
    let t = w.tenant.0;
    assert_eq!(
        (
            w.one(&format!(
                "SELECT count(*) FROM memberships WHERE tenant_id = '{t}' AND role = 'learner'"
            ))
            .await,
            w.counts().await.2
        ),
        (4, 4),
        "four adds at once: four children, all four listed on the parent"
    );
}

/// The route adds a child on the pack's own list of who creates a pupil (`people.create_pupil_roles` names the
/// parent), and refuses it, 403 and nothing kept, once the agency's list leaves the parent out (k-create-roles).
#[tokio::test]
async fn adds_a_child_only_while_the_agency_lists_parents() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the pack lists parents for the route: {j}"
    );
    let admin = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(admin), w.net, "coordinator", &[w.net])
        .await;
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "people.create_pupil_roles",
            json!(["manager"]),
        )
        .await
        .unwrap();
    let before = w.counts().await;
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "the route under an agency that lists no parent: {j}"
    );
    assert_eq!(w.counts().await, before, "a refused add keeps nothing");
}

/// A page that offers no choice names no membership (k-page-calls-family): the child is listed on the caller's own
/// live guardian membership, the one at the site the record names if it names one, and lives at that site.
#[tokio::test]
async fn a_child_added_without_a_membership_goes_on_the_parents_own() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let t = w.tenant.0;
    let post = async |tok: &str, m: J, fields: J| {
        let mut body = json!({ "entity": "individual", "fields": fields });
        if !m.is_null() {
            body["membership_id"] = m;
        }
        w.post(tok, body).await
    };
    let bare = json!({ "first_name": "Lea", "last_name": "Martin", "kind": "learner" });
    let mut north = bare.clone();
    north["site_id"] = json!(w.site_a);
    // Before theirs: another parent's, and a staff role of their own at the same site.
    let (staff, ended) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let add = async |id: Uuid, who: Uuid, role: &str, end: &str| {
        w.db.exec(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, ends_at) VALUES \
             ('{t}', '{id}', '{who}', '{}', '{role}', {end})",
            w.site_a
        ))
        .await
    };
    add(Uuid::from_u128(3), Uuid::new_v4(), "parent", "NULL").await;
    add(staff, w.parent, "tutor", "NULL").await;
    let listed = async |site: Uuid| {
        w.one(&format!(
            "SELECT coalesce(sum(jsonb_array_length(children)), 0)::int8 FROM memberships WHERE tenant_id = '{t}' \
             AND actor_id = '{}' AND role = 'parent' AND org_unit_id = '{site}'",
            w.parent
        ))
        .await
    };
    let (st, j) = post(&w.ptok, J::Null, north.clone()).await;
    assert_eq!(st, StatusCode::OK, "CHILD HOME ROLE: {j}");
    assert_eq!(w.counts().await.2, 1, "it is listed on the parent's own");
    // An ended guardian role of theirs, before the live one.
    add(ended, w.parent, "parent", "now() - interval '1 hour'").await;
    let (st, j) = post(&w.ptok, J::Null, north.clone()).await;
    assert_eq!(st, StatusCode::OK, "CHILD HOME LIVE: {j}");
    assert_eq!(w.counts().await.2, 2);
    // A site where they have no guardian role is refused as an unknown one: it is not changed to theirs, and the
    // refusal is about the site, not about them.
    let mut south = bare.clone();
    south["site_id"] = json!(w.site_b);
    let before = w.counts().await;
    let (st, j) = post(&w.ptok, J::Null, south).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::NOT_FOUND, &json!("field.ref_not_found")),
        "CHILD HOME ELSEWHERE: {j}"
    );
    assert_eq!(w.counts().await, before);
    // A record that names no site lives at the membership's.
    let (st, j) = post(&w.ptok, J::Null, bare.clone()).await;
    assert_eq!(st, StatusCode::OK, "CHILD HOME FILL: {j}");
    let here = format!(
        "SELECT count(*) FROM individuals WHERE tenant_id = '{t}' AND site_id = '{}'",
        w.site_a
    );
    assert_eq!((w.one(&here).await, w.counts().await.2), (3, 3));
    // A form sends what it holds empty as null, the membership and the site alike.
    let mut empty = bare.clone();
    empty["site_id"] = J::Null;
    let body = json!({ "entity": "individual", "membership_id": null, "fields": empty });
    let (st, j) = w.post(&w.ptok, body).await;
    assert_eq!(st, StatusCode::OK, "CHILD HOME NULL: {j}");
    assert_eq!((w.one(&here).await, w.counts().await.2), (4, 4));
    // With a guardian role at two sites, the site the record names decides; without one, the first.
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = NULL, org_unit_id = '{}' WHERE tenant_id = '{t}' AND id = '{ended}'",
        w.site_b
    ))
    .await;
    let (st, j) = post(&w.ptok, J::Null, north).await;
    assert_eq!(st, StatusCode::OK, "CHILD HOME SITE: {j}");
    assert_eq!(
        (listed(w.site_a).await, listed(w.site_b).await),
        (5, 0),
        "CHILD HOME SITE listed: at another site than the child's"
    );
    let (st, j) = post(&w.ptok, J::Null, bare.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!((listed(w.site_a).await, listed(w.site_b).await), (5, 1));
    // Nobody's guardian adds none, and a membership that is no id is refused at the input.
    let ttok = w.s.auth.issue(w.tenant, ActorId(w.tutor), 3600).unwrap();
    let before = w.counts().await;
    for (tok, m, code) in [
        (&ttok, J::Null, "identity.not_guardian"),
        (&w.ptok, json!("mine"), "field.wrong_type"),
    ] {
        let (st, j) = post(tok, m, bare.clone()).await;
        assert_eq!(j["code"], code, "CHILD HOME refused: {st} {j}");
    }
    assert_eq!(w.counts().await, before);
}
/// A guardian adding a child through `POST /v1/children` sets no department or programme on the child's record
/// (k-parent-adds-child-fields): each opens it to other sites' coordinators, and the record is created under the
/// parent-adds-child grant (its follower case is proven in guardian_view). The parent is also a coordinator at site
/// B, so they see its programme. Each refusal lists no child and keeps no record; the same child without them is added.
#[tokio::test]
async fn a_guardian_adds_a_child_the_site_alone_reads() {
    let Some(w) = world(manifest::tutoring()).await else {
        return;
    };
    let t = w.tenant.0;
    let programme = Uuid::now_v7();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(w.parent),
        w.site_b,
        "coordinator",
        &[w.site_b],
    )
    .await;
    w.db.exec(&format!(
        "INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{t}', '{programme}', 'Reading', 'active')"
    ))
    .await;
    let before = w.counts().await;
    for (field, value, by) in [
        ("department", json!("North"), "a department"),
        ("programme_id", json!(programme), "a programme"),
    ] {
        let mut f = w.child(w.site_a, "learner");
        f[field] = value;
        let (st, j) = w.add(&w.ptok, w.pm, f).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "a guardian adds a child read beyond the site by {by}: {j}"
        );
        assert_eq!(w.counts().await, before, "a refusal by {by} leaves nothing");
    }
    let (st, j) = w.add(&w.ptok, w.pm, w.child(w.site_a, "learner")).await;
    assert_eq!(st, StatusCode::OK, "the child the site alone reads: {j}");
}
