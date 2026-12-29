//! Sign-ins (kernel `sign_ins`): the edge notes a member's request, and `/v1/history/{entity}/{id}/sign-ins` lists those
//! of a record's person, newest first, for the roles the agency lists.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::{Extension, Json, Router, routing::get};
use kernel::sign_ins::Used;
use kernel_api::{ActorId, PortError, PortResult, RequestCtx, TenantId, settings};
use serde_json::{Value as J, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::records::{PAGE_SIZE_MAX, bad_id, bp};
use crate::{Problem, Shared, ctx};

/// How often one member's requests ask the database whether a line is due: the least `people.sign_in_every_minutes`.
const ASK_EVERY: Duration = Duration::from_secs(300);
/// How long one line may take to write before it is given up.
const GIVE_UP: Duration = Duration::from_secs(5);
/// How many lines are written at once: past it a request leaves its line to the member's next one.
const AT_ONCE: usize = 4;

/// When each member's request last asked, and the lines being written.
pub(crate) struct Asked {
    last: Mutex<HashMap<(TenantId, ActorId), Instant>>,
    writing: Arc<Semaphore>,
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            last: Mutex::default(),
            writing: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }
}

impl Asked {
    fn last(&self) -> MutexGuard<'_, HashMap<(TenantId, ActorId), Instant>> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The right to ask for a line of this member at `now`: none when they asked a moment ago, or when too many lines
    /// are being written. At most `members` are remembered: past it all are forgotten, and asked for again.
    fn due(
        &self,
        who: (TenantId, ActorId),
        members: usize,
        now: Instant,
    ) -> Option<OwnedSemaphorePermit> {
        let mut m = self.last();
        if (m.get(&who)).is_some_and(|t| now.duration_since(*t) < ASK_EVERY) {
            return None;
        }
        let permit = self.writing.clone().try_acquire_owned().ok()?;
        if m.len() >= members {
            m.clear();
        }
        m.insert(who, now);
        Some(permit)
    }

    /// The member's last ask left nothing: their next request asks again.
    fn forget(&self, who: (TenantId, ActorId)) {
        self.last().remove(&who);
    }
}

/// Notes the caller's request beside it: the request never waits for the line, and one that cannot be written, or not
/// soon, is logged and left to the member's next request.
pub(crate) fn note(s: &Shared, c: &RequestCtx, h: &HeaderMap) {
    let who = (c.tenant, c.actor);
    let Ok(members) = crate::auth::keys_max(&s.kernel) else {
        return;
    };
    let Some(permit) = s.edge.sign_ins.due(who, members, Instant::now()) else {
        return;
    };
    let sent = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok());
    let used = used(sent.unwrap_or(""));
    let (s, c) = (s.clone(), *c);
    tokio::spawn(async move {
        let _permit = permit;
        let noted = tokio::time::timeout(GIVE_UP, s.kernel.note_sign_in(&c, used)).await;
        let Some(failed) = failed(noted.ok()) else {
            return;
        };
        s.edge.sign_ins.forget(who);
        eprintln!("sign-ins {}: {failed}", c.tenant);
    });
}

/// Why a line was not written though it may be due (`noted` is none when it took too long): the member's next request
/// asks again. Someone who may do nothing here, their access ended, has no line to ask for: not a failure.
fn failed(noted: Option<PortResult<bool>>) -> Option<String> {
    match noted {
        Some(Ok(_) | Err(PortError::Forbidden)) => None,
        Some(Err(e)) => Some(e.reason().to_string()),
        None => Some("too slow".to_string()),
    }
}

/// The device, the system and the browser a user agent names, in a few words of ours; `other` for the rest. The order
/// matters: a browser also names the ones it descends from.
fn used(agent: &str) -> Used {
    let first = |l: &[(&str, &'static str)]| {
        (l.iter().find(|(x, _)| agent.contains(x))).map_or("other", |(_, name)| *name)
    };
    let os = first(&[
        ("iPhone", "ios"),
        ("iPad", "ios"),
        ("CFNetwork", "ios"),
        ("Android", "android"),
        ("okhttp", "android"),
        ("Windows", "windows"),
        ("CrOS", "chromeos"),
        ("Mac OS X", "macos"),
        ("Linux", "linux"),
    ]);
    let device = match os {
        "ios" if agent.contains("iPad") => "tablet",
        "android" if agent.contains("Android") && !agent.contains("Mobile") => "tablet",
        "ios" | "android" => "phone",
        "other" => "other",
        _ => "computer",
    };
    let browser = first(&[
        ("CFNetwork", "app"),
        ("okhttp", "app"),
        ("Edg", "edge"),
        ("OPR/", "opera"),
        ("SamsungBrowser", "samsung"),
        ("Firefox", "firefox"),
        ("FxiOS", "firefox"),
        ("CriOS", "chrome"),
        ("Chrome", "chrome"),
        ("Safari", "safari"),
    ]);
    Used {
        device,
        os,
        browser,
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/history/{entity}/{id}/sign-ins", get(list))
}

async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<Extension<crate::auth::SignedIn>>,
    Path((e, i)): Path<(String, String)>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = bp(&s, &e)?;
    let max = settings::int(s.kernel.as_ref(), &c, PAGE_SIZE_MAX).await?;
    let max = u32::try_from(max).unwrap_or(u32::MAX);
    let l = s.kernel.sign_ins(&c, &b.table, bad_id(&i)?, max).await?;
    let items: Vec<J> = (l.items.iter())
        .map(|x| json!({ "at": x.at, "device": x.device, "os": x.os, "browser": x.browser }))
        .collect();
    Ok(Json(json!({ "items": items, "truncated": l.truncated })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a member used is told in our words, and a client that says nothing known is `other`.
    #[test]
    fn a_user_agent_becomes_a_few_words() {
        for (agent, want) in [
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/143.0 Safari/537.36 Edg/143.0",
                ("computer", "windows", "edge"),
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1 Version/19.0 Mobile Safari/604.1",
                ("phone", "ios", "safari"),
            ),
            (
                "Mozilla/5.0 (Linux; Android 16; SM-X710) AppleWebKit/537.36 Chrome/143.0 Safari/537.36",
                ("tablet", "android", "chrome"),
            ),
            (
                "Mozilla/5.0 (X11; Linux x86_64; rv:145.0) Gecko/20100101 Firefox/145.0",
                ("computer", "linux", "firefox"),
            ),
            ("okhttp/4.12.0", ("phone", "android", "app")),
            ("<script>", ("other", "other", "other")),
            ("", ("other", "other", "other")),
        ] {
            let u = used(agent);
            assert_eq!((u.device, u.os, u.browser), want, "{agent}");
        }
    }

    /// A line that could not be written, or not soon, is asked for again; one refused to someone whose access ended waits
    /// like any other.
    #[test]
    fn a_refused_line_is_not_asked_for_again() {
        assert_eq!(failed(Some(Ok(false))), None);
        let refused = failed(Some(Err(PortError::Forbidden)));
        assert_eq!(refused, None, "A REFUSAL ASKS AGAIN");
        let fault = failed(Some(Err(PortError::Internal("no room".into()))));
        assert!(fault.is_some(), "A FAULT IS LEFT");
        assert!(failed(None).is_some(), "TOO SLOW IS LEFT");
    }

    /// One member's requests ask once in a while; another member, or another agency, does not wait for them. An ask that
    /// left nothing is asked again at once, and none asks while too many lines are being written.
    #[test]
    fn a_members_requests_ask_once_in_a_while() {
        let a = Asked::default();
        let id = kernel_api::Uuid::new_v4;
        let (t, me, now) = (TenantId(id()), ActorId(id()), Instant::now());
        let due = |t, who, at| a.due((t, who), 10, at);
        assert!(due(t, me, now).is_some());
        let soon = now + ASK_EVERY - Duration::from_secs(1);
        assert!(due(t, me, soon).is_none(), "ASKED TOO SOON");
        assert!(due(t, ActorId(id()), now).is_some());
        assert!(due(TenantId(id()), me, now).is_some());
        a.forget((t, me));
        assert!(due(t, me, soon).is_some(), "NOT ASKED AGAIN");
        assert!(due(t, me, soon + ASK_EVERY).is_some());
        let held: Vec<_> = (0..AT_ONCE)
            .map(|_| due(t, ActorId(id()), now).expect("a place"))
            .collect();
        let late = ActorId(id());
        assert!(due(t, late, now).is_none(), "TOO MANY AT ONCE");
        drop(held);
        assert!(
            due(t, late, now).is_some(),
            "a refused ask is not remembered"
        );
    }
}
