//! A person's own push devices (ADR 045) on a real database: registered for the session's person only, one token for
//! one person, the device seen last preferred, the limit, no token in an answer, and a device that serves its person
//! only while they hold a live membership.
use kernel_api::messaging::{DeliveryIntent, Targets};
use kernel_api::{
    ActorId, Cause, ListQuery, Op, PortError, RecordId, Records, RequestCtx, TenantId, Value, Write,
};
use serde_json::Value as J;
use uuid::Uuid;

use super::notify_recipients::{Agency, W, telling_on, world_on};

fn me(a: &Agency, who: Uuid) -> RequestCtx {
    RequestCtx::user(a.id, ActorId(who))
}

/// The device ids of a list answer, seen last first.
fn ids(list: &J) -> Vec<Uuid> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|d| d["device"].as_str().unwrap().parse().unwrap())
        .collect()
}

impl W {
    async fn points(&self, t: TenantId, cond: &str) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM contact_points WHERE tenant_id = '{}' AND channel = 'push' AND {cond}",
                t.0
            ))
            .await
    }
}

async fn staff() -> Option<(W, Agency, Uuid, Uuid)> {
    let w = world_on(telling_on("[{ field: provider_id }]", "push", "")).await?;
    let a = w.agency().await;
    let me = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let colleague = w.member(&a, "coordinator", a.here, &[a.here]).await;
    Some((w, a, me, colleague))
}

/// A token or a device id another person holds moves to the caller: never two people on one token. Another agency's
/// rows are not touched (row-level security), and no answer holds a token.
#[tokio::test]
async fn a_token_belongs_to_the_person_signed_in_last() {
    let Some((w, a, me_, colleague)) = staff().await else {
        return;
    };
    let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
    let list =
        w.k.put_device(&me(&a, me_), phone, "tok-1", "ios")
            .await
            .unwrap();
    assert_eq!(ids(&list), vec![phone]);
    assert!(
        !list.to_string().contains("tok-1"),
        "PUSH: A TOKEN IN THE ANSWER: {list}"
    );
    assert_eq!(list[0]["platform"], "ios");

    // The colleague signs in on my phone (a new install id, the same token): it is theirs now.
    let list =
        w.k.put_device(&me(&a, colleague), tablet, "tok-1", "ios")
            .await
            .unwrap();
    assert_eq!(ids(&list), vec![tablet]);
    assert_eq!(
        w.points(a.id, "value = 'tok-1'").await,
        1,
        "PUSH: A TOKEN ON TWO PEOPLE"
    );
    assert_eq!(
        ids(&w.k.devices(&me(&a, me_)).await.unwrap()),
        Vec::<Uuid>::new()
    );

    // I register under the colleague's device id: the id moves to me, with my token.
    let moved =
        w.k.put_device(&me(&a, me_), tablet, "tok-2", "android")
            .await;
    assert!(
        moved.is_ok(),
        "PUSH: ANOTHER PERSON KEEPS THE DEVICE ID (refused: {moved:?})"
    );
    let theirs = ids(&w.k.devices(&me(&a, colleague)).await.unwrap());
    assert_eq!(
        theirs,
        Vec::<Uuid>::new(),
        "PUSH: ANOTHER PERSON KEEPS THE DEVICE ID"
    );
    assert_eq!(ids(&w.k.devices(&me(&a, me_)).await.unwrap()), vec![tablet]);
    assert_eq!(w.points(a.id, &format!("party_id = '{me_}'")).await, 1);

    // Another agency holds the same token for its own person: neither agency's row moves.
    let b = w.agency().await;
    let them = w.member(&b, "coordinator", b.here, &[b.here]).await;
    w.k.put_device(&me(&b, them), Uuid::new_v4(), "tok-2", "web")
        .await
        .unwrap();
    assert_eq!(w.points(a.id, "value = 'tok-2'").await, 1);
    assert_eq!(w.points(b.id, "value = 'tok-2'").await, 1);

    // Signing out removes the device; removing one that is not mine changes nothing.
    w.k.delete_device(&me(&a, colleague), tablet).await.unwrap();
    assert_eq!(ids(&w.k.devices(&me(&a, me_)).await.unwrap()), vec![tablet]);
    w.k.delete_device(&me(&a, me_), tablet).await.unwrap();
    assert_eq!(w.points(a.id, "true").await, 0);
    w.db.drop_db().await;
}

/// The device seen last is the only preferred one; one past `messaging.push_max_devices` (10) removes the device seen
/// least recently.
#[tokio::test]
async fn the_device_seen_last_is_used_and_the_oldest_goes() {
    let Some((w, a, me_, _)) = staff().await else {
        return;
    };
    let devices: Vec<Uuid> = (0..11).map(|_| Uuid::new_v4()).collect();
    for (i, d) in devices.iter().enumerate() {
        w.k.put_device(&me(&a, me_), *d, &format!("tok-{i}"), "android")
            .await
            .unwrap();
    }
    let list = ids(&w.k.devices(&me(&a, me_)).await.unwrap());
    assert_eq!(list.len(), 10, "PUSH: ONE PAST THE LIMIT STAYS");
    assert_eq!(list[0], devices[10], "seen last first");
    assert!(!list.contains(&devices[0]), "the oldest stays");
    let latest = format!("preferred AND id = '{}'", devices[10]);
    assert_eq!(
        w.points(a.id, &latest).await,
        1,
        "PUSH: THE DEVICE SEEN LAST IS NOT PREFERRED"
    );
    assert_eq!(w.points(a.id, "preferred").await, 1);
    // The first one again: it is seen last now.
    w.k.put_device(&me(&a, me_), devices[1], "tok-1", "android")
        .await
        .unwrap();
    assert_eq!(
        w.points(a.id, &format!("preferred AND id = '{}'", devices[1]))
            .await,
        1
    );
    assert_eq!(w.points(a.id, "preferred").await, 1);
    // Removing the preferred one prefers the next.
    w.k.delete_device(&me(&a, me_), devices[1]).await.unwrap();
    assert_eq!(
        w.points(a.id, &format!("preferred AND id = '{}'", devices[10]))
            .await,
        1
    );
    w.db.drop_db().await;
}

/// Only a person signed in for themself: acting for someone and a system cause are refused, and so are a bad token
/// and an unknown platform; nothing is written.
#[tokio::test]
async fn only_a_person_for_themself_registers() {
    let Some((w, a, me_, colleague)) = staff().await else {
        return;
    };
    let d = Uuid::new_v4();
    let acting = RequestCtx::on_behalf(a.id, ActorId(colleague), ActorId(me_));
    let timer = RequestCtx {
        cause: Cause::Timer,
        ..me(&a, me_)
    };
    for ctx in [&acting, &timer] {
        let r = w.k.put_device(ctx, d, "tok", "web").await;
        assert!(
            matches!(r, Err(PortError::Forbidden)),
            "PUSH: NOT FOR THEMSELF: {r:?}"
        );
        assert!(matches!(w.k.devices(ctx).await, Err(PortError::Forbidden)));
        assert!(matches!(
            w.k.delete_device(ctx, d).await,
            Err(PortError::Forbidden)
        ));
    }
    for (token, platform) in [("", "web"), ("two words", "web"), ("tok", "watch")] {
        let r = w.k.put_device(&me(&a, me_), d, token, platform).await;
        assert!(
            matches!(r, Err(PortError::Invalid(_))),
            "{token:?} {platform:?}: {r:?}"
        );
    }
    assert_eq!(w.points(a.id, "true").await, 0);
    w.db.drop_db().await;
}

/// A device serves its person while they hold a live membership. A pack flow step does not judge its recipient on
/// their access (an automation's does), so once a beneficiary's role has ended at its set time, with no command, the
/// dispatcher finds no device for them.
#[tokio::test]
async fn a_device_serves_only_a_live_member() {
    const STEP: &str = "provider_late.tell_beneficiary";
    let pushed = super::commands::pack_with(&[(
        "packs/tutoring/blueprints/occurrence.yaml",
        "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: in_app\n",
        "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: push\n",
    )]);
    let Some(w) = world_on(pushed).await else {
        return;
    };
    let a = w.agency().await;
    let live = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let gone = w.member(&a, "coordinator", a.here, &[a.here]).await;
    for (who, tok) in [(live, "tok-l"), (gone, "tok-g")] {
        w.k.put_device(&me(&a, who), Uuid::new_v4(), tok, "ios")
            .await
            .unwrap();
    }
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = '2026-12-01T11:00:00Z' WHERE tenant_id = '{}' AND actor_id = '{gone}'",
        a.id.0
    ))
    .await;
    let sys = RequestCtx::system(a.id, Cause::Timer);
    for who in [live, gone] {
        let i = DeliveryIntent {
            flow: "occurrence".into(),
            step: STEP.into(),
            recipient: who,
            record: RecordId(Uuid::new_v4()),
            occurrence: "late-1".into(),
            params: serde_json::json!({ "title": "Maths", "starts_at": "2026-12-01T16:00:00+00:00" }),
            targets: Targets::default(),
        };
        w.k.batch(&sys, vec![Write::Deliver(Box::new(i))])
            .await
            .unwrap();
    }
    let sent = w.captured(&a).await;
    let to: Vec<_> = sent.iter().map(|m| (m.to, m.address.clone())).collect();
    assert!(
        !to.iter().any(|(p, _)| *p == gone),
        "PUSH: A DEVICE OF A PERSON WHOSE ROLE ENDED: {to:?}"
    );
    assert_eq!(to, vec![(live, Some("tok-l".to_string()))]);
    let kept = format!("party_id = '{gone}'");
    assert_eq!(
        w.points(a.id, &kept).await,
        1,
        "kept until a command ends the role"
    );
    w.db.drop_db().await;
}

/// Ending a person's last role by command deletes their devices in the same transaction.
#[tokio::test]
async fn ending_the_last_role_deletes_the_devices() {
    let Some((w, a, _, colleague)) = staff().await else {
        return;
    };
    // The colleague's only role is ended by the agency's admin: their devices go in the same transaction.
    w.k.put_device(&me(&a, colleague), Uuid::new_v4(), "tok-c", "web")
        .await
        .unwrap();
    let admin = RequestCtx::user(a.id, a.admin);
    let q = ListQuery::default().filter("actor_id", Op::Eq, Value::Uuid(colleague));
    let rows = w.k.list(&admin, "memberships", q).await.unwrap();
    let Some(Value::Uuid(id)) = rows[0].get("id").cloned() else {
        panic!("{rows:?}")
    };
    w.k.end_membership(&admin, id).await.unwrap();
    let left = w.points(a.id, &format!("party_id = '{colleague}'")).await;
    assert_eq!(left, 0, "PUSH: DEVICES OUTLIVE THE LAST ROLE");
    w.db.drop_db().await;
}

fn refused(r: kernel_api::PortResult<J>) -> Option<String> {
    match r {
        Err(PortError::Refused(reason)) => Some(reason.code.to_string()),
        _ => None,
    }
}

/// A pack that declares no push channel answers `push.not_enabled` on every route, after who may ask, and keeps
/// nothing.
#[tokio::test]
async fn without_a_push_channel_every_route_says_so() {
    let off = super::commands::pack_with(&[(
        "packs/tutoring/messaging.yaml",
        "channels: [in_app, sms, email, push]",
        "channels: [in_app, sms, email]",
    )]);
    let Some(w) = world_on(off).await else {
        return;
    };
    let a = w.agency().await;
    let who = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let ctx = &me(&a, who);
    let off = Some("push.not_enabled".to_string());
    let device = Uuid::new_v4();
    assert_eq!(
        refused(w.k.put_device(ctx, device, "tok", "ios").await),
        off,
        "PUSH: PUT WITH PUSH OFF"
    );
    assert_eq!(
        refused(w.k.devices(ctx).await),
        off,
        "PUSH: GET WITH PUSH OFF"
    );
    assert_eq!(
        refused(w.k.delete_device(ctx, device).await),
        off,
        "PUSH: DELETE WITH PUSH OFF"
    );
    assert_eq!(w.db.count(a.id, "contact_points").await, 0);
    // Who may ask comes first: a system cause is refused as before, whatever the pack.
    let timer = RequestCtx::system(a.id, Cause::Timer);
    assert!(matches!(
        w.k.devices(&timer).await,
        Err(PortError::Forbidden)
    ));
}

/// A device id that is a contact point on another channel (one's own email, a colleague's phone) is never rewritten:
/// refused alike, `push.device_taken`, and the point keeps its value.
#[tokio::test]
async fn an_id_on_another_channel_is_never_rewritten() {
    let Some((w, a, me_, colleague)) = staff().await else {
        return;
    };
    use crate::testkit::ContactPoint;
    let mine =
        w.db.add_contact_point(
            a.id,
            ContactPoint::verified(me_, "email", "me@example.test", &["service"]),
        )
        .await;
    let theirs =
        w.db.add_contact_point(
            a.id,
            ContactPoint::verified(colleague, "sms", "+15550100", &["service"]),
        )
        .await;
    for id in [mine, theirs] {
        assert_eq!(
            refused(w.k.put_device(&me(&a, me_), id, "tok-x", "web").await),
            Some("push.device_taken".to_string()),
            "PUSH: AN ID ON ANOTHER CHANNEL"
        );
    }
    let kept =
        w.db.scalar(&format!(
            "SELECT count(*) FROM contact_points WHERE tenant_id = '{}' AND \
             ((id = '{mine}' AND value = 'me@example.test' AND party_id = '{me_}') OR \
              (id = '{theirs}' AND value = '+15550100' AND party_id = '{colleague}'))",
            a.id.0
        ))
        .await;
    assert_eq!(kept, 2, "PUSH: A NON-PUSH POINT REWRITTEN");
    assert_eq!(w.points(a.id, "true").await, 0);
}

/// A device the provider no longer knows (ADR 045 decision 4): the row settles refused, `push.device_gone`, that device
/// goes, it is not tried on the next device, and the next message goes to the device seen last of the rest (not the
/// lowest id). Any other refusal deletes nothing.
#[tokio::test]
async fn a_device_the_provider_gave_up_goes() {
    use adapter_channels::ProviderStub;
    use adapter_channels::push::{Gate, simulator};
    use adapter_channels::wording::{Template, Texts};
    use kernel_api::messaging::{ChannelMode, Channels, Environment, Message};
    use std::sync::Arc;
    struct Pack;
    impl Texts for Pack {
        fn template(&self, _: &Message) -> Option<Template> {
            let text = "Late: {title}".into();
            let dates = Default::default();
            Some(Template {
                text,
                subject: String::new(),
                dates,
            })
        }
    }
    const STEP: &str = "provider_late.tell_beneficiary";
    let pushed = super::commands::pack_with(&[(
        "packs/tutoring/blueprints/occurrence.yaml",
        "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: in_app\n",
        "      - id: tell_beneficiary\n        to: beneficiary_id\n        channel: push\n",
    )]);
    let Some(mut w) = world_on(pushed).await else {
        return;
    };
    w.k = super::notify_recipients::kernel_with(&w.db, pushed, vec![simulator::DECLARATION]);
    let a = w.agency().await;
    w.db.set_test(a.id, false).await;
    w.db.set_environment(a.id, Environment::Production).await;
    let who = w.member(&a, "coordinator", a.here, &[a.here]).await;
    // The agency connects the simulated provider (it reads no key).
    let put = crate::connections::ConnectionPut {
        provider: simulator::ID.into(),
        settings: Default::default(),
        off: None,
    };
    let admin = RequestCtx::user(a.id, a.admin);
    w.k.put_connection(&admin, "push", put).await.unwrap();
    let on = "UPDATE tenant_connections SET state = 'on' WHERE tenant_id = '{t}'";
    w.db.exec(&on.replace("{t}", &a.id.0.to_string())).await;
    // The oldest device has the lowest id: a pick by id, not by when seen, would choose it.
    let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
    let (old, phone, tablet) = (x.min(y), x.max(y), Uuid::new_v4());
    for (d, tok) in [
        (old, "tok-old"),
        (phone, "tok-phone"),
        (tablet, "tok-tablet"),
    ] {
        w.k.put_device(&me(&a, who), d, tok, "android")
            .await
            .unwrap();
    }
    let send = |n: &str| {
        let i = DeliveryIntent {
            flow: "occurrence".into(),
            step: STEP.into(),
            recipient: who,
            record: RecordId(Uuid::new_v4()),
            occurrence: n.into(),
            params: serde_json::json!({ "title": "Maths", "starts_at": "2026-12-01T16:00:00+00:00" }),
            targets: Targets::default(),
        };
        let sys = RequestCtx::system(a.id, Cause::Timer);
        let k = w.k.clone();
        async move {
            k.batch(&sys, vec![Write::Deliver(Box::new(i))])
                .await
                .unwrap();
        }
    };
    let drain = |push: Arc<dyn Channels>| {
        let cap: Arc<dyn Channels> = Arc::new(adapter_channels::CaptureChannels::new());
        let d = crate::Dispatcher::new(w.k.clone(), cap)
            .unwrap()
            .with_adapter("push", push);
        async move { d.drain(a.id).await.unwrap() }
    };
    let settled = |reason: &'static str| {
        let db = &w.db;
        async move {
            db.deliveries(a.id)
                .await
                .into_iter()
                .filter(|r| r.reason.as_deref() == Some(reason))
                .map(|r| r.state)
                .collect::<Vec<_>>()
        }
    };

    // A refusal for another reason: the row settles, every device stays.
    let refusing = Arc::new(ProviderStub::new(ChannelMode::Sandbox));
    refusing.refuse_all();
    send("late-0").await;
    drain(refusing).await;
    assert_eq!(settled("messaging.provider_refused").await.len(), 1);
    assert_eq!(
        ids(&w.k.devices(&me(&a, who)).await.unwrap()).len(),
        3,
        "PUSH: ANOTHER REFUSAL DELETED A DEVICE"
    );

    let sim = simulator::Simulator::default();
    let gate = || -> Arc<dyn Channels> {
        let services: Vec<Box<dyn adapter_channels::push::Service>> = vec![Box::new(sim.clone())];
        Arc::new(Gate::new(w.k.clone(), Box::new(Pack), services))
    };
    sim.forget("tok-tablet");
    send("late-1").await;
    drain(gate()).await;
    assert_eq!(
        settled("push.device_gone").await,
        vec!["refused".to_string()],
        "PUSH: A GONE DEVICE DID NOT SETTLE REFUSED"
    );
    assert!(sim.sent().is_empty(), "tried on the next device");
    assert_eq!(
        ids(&w.k.devices(&me(&a, who)).await.unwrap()),
        vec![phone, old],
        "PUSH: THE GONE DEVICE STAYS"
    );
    send("late-2").await;
    drain(gate()).await;
    let to: Vec<_> = sim.sent().iter().map(|m| m.token.clone()).collect();
    assert_eq!(
        to,
        vec!["tok-phone".to_string()],
        "PUSH: THE NEXT PUSH DID NOT GO TO THE DEVICE SEEN LAST"
    );
    w.db.drop_db().await;
}
