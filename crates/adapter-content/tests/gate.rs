//! The gate without a database: a key replaced while a link is made, what a platform's failure says, and what the
//! simulated platform opens. The rest is tested on the real kernel (`crates/server/tests/content.rs`).
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use adapter_content::simulator::{Closed, DECLARATION, ID, Simulator, open};
use adapter_content::{Account, Failure, Gate, Reply, Service};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome, ProviderDecl};
use kernel_api::content::{ContentLink, LearningContent, Reader};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{
    ActorId, ConfigKey, DateTime, PortError, PortResult, RequestCtx, Settings, TenantId, Utc, Uuid,
    targets,
};

/// A tenant whose connection reads as `first`, then as `then`.
struct Ports {
    first: (ConnectionState, i64),
    then: (ConnectionState, i64),
    reads: AtomicUsize,
    reported: Mutex<Vec<String>>,
}

impl Connections for &Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst);
        let (state, version) = if n == 0 { self.first } else { self.then };
        Ok(Some(Connection {
            kind: kind.into(),
            provider: ID.into(),
            state,
            version,
            settings: Default::default(),
        }))
    }
    async fn connections(&self, _: &RequestCtx) -> PortResult<Vec<Connection>> {
        Ok(vec![])
    }
    async fn report(&self, _: &RequestCtx, _: &str, _: i64, o: Outcome) -> PortResult<()> {
        self.reported.lock().unwrap().push(match o {
            Outcome::Failed(r) => r.code,
            _ => "works".into(),
        });
        Ok(())
    }
}

impl Secrets for &Ports {
    async fn secret_for(&self, _: &RequestCtx, _: &str) -> PortResult<Option<SecretValue>> {
        Ok(Some(SecretValue::new("key")))
    }
}

impl Settings for &Ports {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        key: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<serde_json::Value> {
        Ok(match key.0 {
            "content.roles" => serde_json::json!(["reader"]),
            "content.pages" => serde_json::json!(["c6=/six"]),
            _ => 60.into(),
        })
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.setting(ctx, key).await
    }
}

struct Fails(Failure);

impl Service for Fails {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }
    fn link<'a>(&'a self, _: Account<'a>, _: &'a str, _: DateTime<Utc>) -> Reply<'a> {
        Box::pin(async { Err(self.0) })
    }
}

fn ports(first: (ConnectionState, i64), then: (ConnectionState, i64)) -> Ports {
    Ports {
        first,
        then,
        reads: AtomicUsize::new(0),
        reported: Mutex::default(),
    }
}

async fn link(p: &Ports, service: Box<dyn Service>) -> Result<ContentLink, String> {
    let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(Uuid::nil()));
    let roles = ["reader".to_string()];
    let reader = Reader {
        roles: &roles,
        class: Some("c6"),
    };
    let r = Gate::new(p, vec![service])
        .link(&ctx, reader, DateTime::UNIX_EPOCH)
        .await;
    r.map_err(|e| match e {
        PortError::Refused(r) | PortError::Unavailable(r) => r.code,
        e => format!("{e:?}"),
    })
}

#[tokio::test]
async fn a_key_replaced_while_a_link_is_made_is_not_used() {
    use ConnectionState::{Failing, Off, On, Testing};
    assert!(
        link(&ports((On, 1), (On, 1)), Box::new(Simulator))
            .await
            .is_ok()
    );
    // A failed test in between changes the state alone: the key is the same.
    assert!(
        link(&ports((On, 1), (Failing, 1)), Box::new(Simulator))
            .await
            .is_ok()
    );
    for then in [(Testing, 2), (On, 2), (Off, 1)] {
        assert_eq!(
            link(&ports((On, 1), then), Box::new(Simulator)).await,
            Err("content.not_connected".into()),
            "A LINK WAS MADE WITH A KEY NOBODY TESTED"
        );
    }
}

#[tokio::test]
async fn a_failure_is_a_code_and_marks_the_connection_only_when_it_is_to_blame() {
    let on = (ConnectionState::On, 1);
    for (f, code, reported) in [
        (
            Failure::KeyRefused,
            "content.unavailable",
            Some("connection.key_refused"),
        ),
        (
            Failure::NoAnswer,
            "content.unavailable",
            Some("connection.no_answer"),
        ),
        (Failure::Busy, "content.unavailable", None),
        (Failure::PageRefused, "content.page_refused", None),
    ] {
        let p = ports(on, on);
        assert_eq!(link(&p, Box::new(Fails(f))).await, Err(code.into()));
        let said: Vec<String> = p.reported.lock().unwrap().clone();
        assert_eq!(said, Vec::from_iter(reported.map(String::from)), "{f:?}");
    }
    let failing = (ConnectionState::Failing, 1);
    let p = ports(failing, failing);
    let l = link(&p, Box::new(Simulator)).await.unwrap();
    assert_eq!(*p.reported.lock().unwrap(), ["works"]);
    let shown = format!("{l:?}");
    assert!(
        !shown.contains("signature"),
        "A LINK CAN REACH A LOG: {shown}"
    );
}

#[test]
fn the_simulated_platform_opens_its_own_links_until_they_expire() {
    let key = SecretValue::new("key");
    let at = |s: i64| DateTime::from_timestamp(s, 0).unwrap();
    let account = Account {
        tenant: TenantId(Uuid::nil()),
        settings: &Default::default(),
        key: &key,
    };
    let made = Simulator.link(account, "/six é&x", at(60));
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let url = rt.block_on(made).unwrap();
    assert!(url.contains("page=/six%20%C3%A9%26x&until=60&"), "{url}");
    let signature = url.split_once("signature=").unwrap().1;
    let page = "/six é&x";
    assert_eq!(open(&key, page, 60, signature, at(59)), Ok(()));
    assert_eq!(
        open(&key, page, 60, signature, at(60)),
        Err(Closed::Expired)
    );
    let other = SecretValue::new("other");
    assert_eq!(
        open(&other, page, 60, signature, at(1)),
        Err(Closed::NotOurs)
    );
    assert_eq!(open(&key, page, 61, signature, at(1)), Err(Closed::NotOurs));
    assert_eq!(
        open(&key, "/five", 60, signature, at(1)),
        Err(Closed::NotOurs)
    );
    assert_eq!(open(&key, page, 60, "zz", at(1)), Err(Closed::NotOurs));
}
