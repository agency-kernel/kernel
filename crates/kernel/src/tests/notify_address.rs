//! A message sent to the address its own record holds (`notify.address`, docs/messaging.md): an invited person has no
//! contact point and no access yet.
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use kernel_api::{Record, RecordId, Records, RequestCtx, Value};
use manifest::Manifest;
use uuid::Uuid;

use super::message_channels::set;
use super::notify_recipients::{APP, Agency, W, pack_with, world_on};
use crate::Dispatcher;
use crate::testkit::ContactPoint;

const EMAIL: &str = "invited@example.test";

/// The pack with one more automation: an invitation that is sent writes to its own address on `channel`.
fn inviting(channel: &str) -> &'static Manifest {
    let auto = format!(
        "automations:\n  - id: invited\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
         trigger: {{ state_entered: {{ entity: invitation, states: [open] }} }}\n    actions:\n      - notify:\n          \
         id: tell\n          to: actor_id\n          address: email\n          channel: {channel}\n          \
         link: {{ page: page.invitation, agency: agency }}\n          template: message.test.invited\n          purpose: session_updates\n          payload: {{ person: actor_id }}\n"
    );
    let template = "templates:\n  - key: message.test.invited\n    variables: { person: uuid, open: link }\n    variants:\n      \
                    - { id: default, text: message.test.invited }\n";
    let text = "message.report.write_now:";
    let words = format!("message.test.invited: \"{{person}} {{open}}\"\n{text}");
    let door = "@id(\"automation-reminders\")";
    let sees = format!(
        "@id(\"test-reads-invitations\")\npermit (principal in Role::\"system_reminders\", action == Action::\"view\", \
         resource is Invitation)\nwhen {{ resource.tenant == principal.tenant }};\n\n{door}"
    );
    pack_with(&[
        ("packs/tutoring/access/policies.cedar", door, &sees),
        ("packs/tutoring/automations.yaml", "automations:\n", &auto),
        // The pack's own welcome stays quiet: these tests read theirs.
        (
            "packs/tutoring/automations.yaml",
            "record.kind == null || record.kind == 'staff'",
            "record.kind == 'staff'",
        ),
        ("packs/tutoring/messaging.yaml", "templates:\n", template),
        ("packs/tutoring/i18n/en.yaml", text, &words),
        ("packs/tutoring/i18n/fr.yaml", text, &words),
    ])
}

impl W {
    /// An invitation the agency's coordinator writes and sends to `who` at `EMAIL`.
    async fn invited(&self, a: &Agency, who: Uuid) -> Uuid {
        let ctx = RequestCtx::user(a.id, a.admin);
        let fields = Record::from([
            ("org_unit_id".to_string(), Value::Uuid(a.here)),
            ("actor_id".to_string(), Value::Uuid(who)),
            ("email".to_string(), Value::Text(EMAIL.into())),
        ]);
        let made = self.k.create(&ctx, "invitations", fields).await.unwrap();
        let Value::Uuid(id) = made["id"] else {
            panic!("{made:?}")
        };
        let hours = Record::from([("valid_hours".to_string(), Value::Int(48))]);
        self.k
            .command(
                &ctx,
                "invitations",
                RecordId(id),
                "invite",
                hours,
                Record::new(),
            )
            .await
            .unwrap();
        id
    }

    async fn ended(&self, a: &Agency, who: Uuid) -> (String, Option<String>) {
        let rows = self.db.deliveries(a.id).await;
        let r = rows.into_iter().find(|r| r.recipient == who).expect("told");
        (r.state, r.reason)
    }
}

/// The message goes to the address as it is when it is sent; the outbox keeps none. An opt-out still wins, and an
/// address erased meanwhile reaches nobody.
#[tokio::test]
async fn an_invited_person_is_written_to_at_the_invitations_address() {
    let Some(w) = world_on(inviting("email")).await else {
        return;
    };
    let a = w.agency().await;
    // The agency sends this message on another channel: the address stays with the email provider all the same.
    let sms = serde_json::json!({ "message.test.invited": { "email": "sms" } });
    set(&w, &a, "messaging.channels", sms).await.unwrap();
    let who = w.member(&a, "tutor", a.here, &[]).await;
    let id = w.invited(&a, who).await;
    assert_eq!(w.told(&a).await, vec![who]);
    let kept = format!("SELECT count(*) FROM deliveries d WHERE d::text LIKE '%{EMAIL}%'");
    assert_eq!(w.db.scalar(&kept).await, 0, "the outbox stores the address");
    let moved = "UPDATE invitations SET email = 'corrected@example.test'";
    w.db.exec(moved).await;
    let got = w.captured(&a).await;
    assert_eq!(
        got.len(),
        1,
        "someone who cannot view the invitation is still written to"
    );
    assert_eq!((got[0].to, got[0].record.0), (who, id));
    assert_eq!(got[0].channel, "email", "another provider gets the address");
    assert_eq!(got[0].address.as_deref(), Some("corrected@example.test"));
    let link = format!("{APP}#/page.invitation?id={id}&agency={}", a.id.0);
    assert_eq!(got[0].params["open"], link, "the link names the agency");

    let quiet = w.member(&a, "tutor", a.here, &[]).await;
    let point = ContactPoint {
        party: quiet,
        channel: "email",
        value: "own@example.test",
        verified: true,
        purposes: &["session_updates"],
        preferred: true,
        opted_out: true,
    };
    w.db.add_contact_point(a.id, point).await;
    let erased = w.member(&a, "tutor", a.here, &[]).await;
    w.invited(&a, quiet).await;
    let gone = w.invited(&a, erased).await;
    w.told(&a).await;
    let blank = format!("UPDATE invitations SET email = ' ' WHERE id = '{gone}'");
    w.db.exec(&blank).await;
    assert!(
        w.captured(&a).await.is_empty(),
        "an opted-out person's address is used"
    );
    let refused = |code: &str| ("refused".to_string(), Some(code.to_string()));
    assert_eq!(w.ended(&a, quiet).await, refused("messaging.opted_out"));
    assert_eq!(
        w.ended(&a, erased).await,
        refused("messaging.no_contact_point")
    );
    w.db.drop_db().await;
}

/// The app's inbox has no address: such a step reaches nobody there, whatever channel the platform makes an inbox.
#[tokio::test]
async fn an_address_step_never_writes_to_an_inbox() {
    let Some(W { db, k }) = world_on(inviting("email")).await else {
        return;
    };
    let inbox = ("messaging.inbox_channels", serde_json::json!(["email"]));
    let k = Arc::into_inner(k).unwrap();
    let k = Arc::new(k.with_platform_setting(inbox.0, inbox.1).unwrap());
    let w = W { db, k };
    let a = w.agency().await;
    let who = w.member(&a, "tutor", a.here, &[]).await;
    w.invited(&a, who).await;
    w.told(&a).await;
    let cap = Arc::new(CaptureChannels::new());
    let d = Dispatcher::new(w.k.clone(), cap.clone()).unwrap();
    d.drain(a.id).await.unwrap();
    assert_eq!(
        w.ended(&a, who).await,
        ("refused".into(), Some("messaging.no_contact_point".into())),
        "an address step wrote to an inbox"
    );
    w.db.drop_db().await;
}
