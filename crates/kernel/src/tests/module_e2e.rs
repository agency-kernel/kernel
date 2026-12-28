//! The occurrences module over the real kernel and the video stub: modules only hold ports.
use std::sync::Arc;

use adapter_video::StubVideoRooms;
use kernel_api::{ActorId, PortError, RequestCtx, TimeDelta, Utc};
use mod_occurrences::{NewOccurrence, OccurrencePatch, Occurrences};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{PrincipalInfo, StaticDirectory};

#[tokio::test]
async fn module_through_kernel() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    add_tenant(&admin, b.id.0, "shared", None, None).await;
    let (coord, tutor, parent, other) =
        (Uuid::new_v4(), a.tutors[3], Uuid::new_v4(), Uuid::new_v4());
    let dir = Arc::new(StaticDirectory::default());
    dir.insert(
        a.id,
        ActorId(coord),
        PrincipalInfo::single("coordinator", vec![a.org.net], vec![]),
    );
    dir.insert(
        a.id,
        ActorId(tutor),
        PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        },
    );
    dir.insert(
        a.id,
        ActorId(parent),
        PrincipalInfo {
            roles: vec!["parent".into()],
            children: [("parent".to_string(), vec![a.children[5]])].into(),
            ..Default::default()
        },
    );
    dir.insert(
        b.id,
        ActorId(other),
        PrincipalInfo::single("coordinator", vec![b.org.net], vec![]),
    );
    // The kernel's clock is far from wall time here; the substitute window is not exercised in this test.
    let kernel = Arc::new(db.kernel(dir, Utc::now().timestamp(), 4, &[]));
    let video = Arc::new(StubVideoRooms::new());
    let bp = Arc::new(
        manifest::tutoring()
            .blueprint("occurrence")
            .cloned()
            .expect("occurrence blueprint"),
    );
    let m = Occurrences::new(kernel.clone(), video.clone(), kernel.clone(), bp, |t| {
        crate::automations::principal_ctx(t, mod_occurrences::holidays::PRINCIPAL)
    });

    // Whole seconds: Postgres keeps microseconds, so a nanosecond timestamp would not round-trip.
    let start = kernel_api::DateTime::from_timestamp(Utc::now().timestamp() - 7200, 0).unwrap();
    let new = NewOccurrence {
        site_id: a.org.sites[1][2],
        provider_id: tutor,
        beneficiary_id: Some(a.children[5]),
        substitute_id: None,
        classroom_id: None,
        title: "Physics".into(),
        starts_at: start,
        ends_at: start + TimeDelta::hours(1),
        now: start,
        online: true,
        allow_closed_day: false,
        kind: None,
        parent_id: None,
        more: Default::default(),
    };
    let c = ctx(a.id, coord);
    let o = m.create(&c, new.clone()).await.unwrap();
    // G11: the room's link is a record of its own (`occurrence_room`), which only the flow principal may see: the
    // coordinator who created the session reads none, the flow principal reads the one the module stored.
    let rooms = |who: RequestCtx| {
        let kernel = kernel.clone();
        async move {
            kernel_api::Records::list(
                kernel.as_ref(),
                &who,
                "occurrence_rooms",
                Default::default(),
            )
            .await
        }
    };
    assert_eq!(
        rooms(c).await.map(|v| v.len()).unwrap_or(0),
        0,
        "a coordinator sees no room record"
    );
    let flow = rooms(RequestCtx::system(a.id, kernel_api::Cause::Flow))
        .await
        .unwrap();
    assert_eq!(
        flow.len(),
        1,
        "the flow principal reads the room the module stored: {flow:?}"
    );
    assert_eq!(
        flow[0].get("occurrence_id"),
        Some(&kernel_api::Value::Uuid(o.id.0))
    );
    assert_eq!(video.open_count(&c), 1);

    for who in [coord, tutor, parent] {
        let l = m.list(&ctx(a.id, who), Utc::now(), 20).await.unwrap();
        assert_eq!(
            l.iter().map(|x| x.id).collect::<Vec<_>>(),
            vec![o.id],
            "visible to {who}"
        );
    }
    assert!(
        m.list(&ctx(b.id, other), Utc::now(), 20)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        m.detail(&ctx(b.id, other), o.id).await,
        Err(PortError::NotFound)
    );

    // "done" is decided by the clock and presence (a timer), never set by hand.
    let by_hand = m
        .update(
            &ctx(a.id, tutor),
            o.id,
            OccurrencePatch {
                status: Some("done".into()),
                version: Some(o.version),
                ..Default::default()
            },
        )
        .await;
    assert!(
        matches!(&by_hand, Err(PortError::Refused(r)) if r.code == "lifecycle.transition_not_allowed"),
        "{by_hand:?}"
    );
    let moved = OccurrencePatch {
        ends_at: Some(start + TimeDelta::hours(2)),
        version: Some(o.version),
        ..Default::default()
    };
    assert_eq!(
        m.update(&ctx(a.id, coord), o.id, moved)
            .await
            .unwrap()
            .ends_at,
        start + TimeDelta::hours(2)
    );
    // The module no longer checks the window on update: the blueprint's record rule, in the kernel, refuses it.
    let back = OccurrencePatch {
        ends_at: Some(start - TimeDelta::hours(1)),
        version: Some(o.version + 1),
        ..Default::default()
    };
    let r = m.update(&ctx(a.id, coord), o.id, back).await;
    assert!(
        matches!(&r, Err(PortError::Invalid(x)) if x.code == "occurrence.ends_before_start"),
        "a module route wrote an end before the start: {r:?}"
    );
    assert_eq!(
        m.update(
            &ctx(a.id, parent),
            o.id,
            OccurrencePatch {
                title: Some("x".into()),
                version: Some(o.version + 1),
                ..Default::default()
            }
        )
        .await,
        // The parent sees the occurrence (their child's), so the refusal is 403, not 404 (ADR 024).
        Err(PortError::Forbidden)
    );
    // A refused create leaves no room behind.
    assert_eq!(
        m.create(&ctx(a.id, tutor), new).await,
        Err(PortError::Forbidden)
    );
    assert_eq!(video.open_count(&c), 1);

    drop(m);
    drop(kernel);
    db.drop_all(&[]).await;
}
