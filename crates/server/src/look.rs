//! The agency's own colours (`brand.palette`) in the app it opens: the theme files of a build (`theme/<name>/*.json`,
//! `crate::ui`) are answered with every colour drawn from the pack's look and the agency's published palette, so a
//! change shows with no new build, on the signed-out page too. Without a palette, or with one that has become
//! unreadable over a newer pack's look, a file is answered as built; so is every file of a build whose look comes from
//! another pack than this server's (`theme_pack`), where the palette was never checked.
//!
//! These files are asked without a sign-in, so the database is never asked by a request itself: a task of its own reads
//! an agency's palette, one at a time and at most once per `ui.look_cache_seconds`, whoever asks, leaves or comes back.
//! A request waits for it no longer than `ui.look_wait_ms`, then takes what was last read, or the file as built. A read
//! that fails changes nothing.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Cause, ConfigKey, RequestCtx, Settings, TenantId, Uuid};
use manifest::theme::{Palette, Theme};
use tokio::sync::watch;

use crate::Shared;
use crate::ui::{Mount, Snapshot, decode};

const PALETTE: ConfigKey = ConfigKey("brand.palette");
const CACHE_SECONDS: ConfigKey = ConfigKey("ui.look_cache_seconds");
const WAIT_MS: ConfigKey = ConfigKey("ui.look_wait_ms");

/// What an agency chose, and its files drawn so far: no more than the build holds.
struct Chosen {
    palette: Palette,
    files: Mutex<HashMap<String, Bytes>>,
}

/// One agency of the build.
struct Agency {
    tenant: TenantId,
    asked: Mutex<Asked>,
    /// What was last read: none before the first answer, and for an agency with nothing to draw. Every end of a read
    /// is sent, a failed one too.
    known: watch::Sender<Option<Arc<Chosen>>>,
}

#[derive(Default)]
struct Asked {
    at: Option<DateTime<Utc>>,
    /// The read under way, since when.
    reading: Option<Instant>,
}

#[derive(Clone)]
struct Look {
    mount: Mount,
    app: Arc<Snapshot>,
    state: Shared,
    agencies: Arc<BTreeMap<String, Arc<Agency>>>,
}

/// `r` (the routes of `mount` over `app`), its theme files in each agency's own colours.
pub fn drawn(
    r: Router<Shared>,
    mount: Mount,
    app: Option<Arc<Snapshot>>,
    state: &Shared,
) -> Router<Shared> {
    let Some(app) = app else { return r };
    let agencies = app.under("data/").filter_map(|(file, bytes)| {
        let name = file.strip_suffix(".json")?;
        let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let tenant: Uuid = data["kernel_tenant"].as_str()?.parse().ok()?;
        let look = app.file(&format!("theme/{name}/pack.json"))?;
        let look: serde_json::Value = serde_json::from_slice(&look).ok()?;
        let ours = look["pack"] == state.manifest.pack.as_str()
            && look["look"] == state.manifest.theme.look_name();
        ours.then(|| {
            let agency = Agency {
                tenant: TenantId(tenant),
                asked: Mutex::default(),
                known: watch::Sender::new(None),
            };
            (name.to_string(), Arc::new(agency))
        })
    });
    let look = Look {
        mount,
        agencies: Arc::new(agencies.collect()),
        app,
        state: state.clone(),
    };
    r.layer(axum::middleware::from_fn_with_state(look, answer))
}

async fn answer(State(look): State<Look>, req: Request, next: Next) -> Response {
    let path = req.uri().path().strip_prefix(look.mount.prefix());
    let path = path.and_then(|p| p.strip_prefix('/')).and_then(decode);
    let res = next.run(req).await;
    let Some(path) = path.filter(|_| res.status().is_success()) else {
        return res;
    };
    let Some(body) = look.file(&path).await else {
        return res;
    };
    // The length is not set yet: the router counts the body it sends.
    (res.into_parts().0, body).into_response()
}

impl Look {
    /// The theme file at `path` in its agency's colours; none: as built.
    async fn file(&self, path: &str) -> Option<Bytes> {
        let name = path.strip_prefix("theme/")?.split('/').next()?;
        let agency = self.agencies.get(name)?;
        let built = self.app.file(path)?;
        let chosen = self.chosen(agency).await?;
        let kept = |f: &Mutex<HashMap<_, Bytes>>| locked(f).get(path).cloned();
        if let Some(done) = kept(&chosen.files) {
            return Some(done);
        }
        let done = coloured(&built, &chosen.palette, &self.state.manifest.theme)?;
        let done = Bytes::from(done);
        locked(&chosen.files).insert(path.to_string(), done.clone());
        Some(done)
    }

    /// What the agency chose, read again when its time has come.
    async fn chosen(&self, agency: &Arc<Agency>) -> Option<Arc<Chosen>> {
        let limit = |key| self.state.kernel.platform_setting(key).ok()?.as_i64();
        let ttl = TimeDelta::seconds(limit(CACHE_SECONDS)?);
        let wait = Duration::from_millis(limit(WAIT_MS)?.try_into().ok()?);
        let now = self.state.clock.now(TenantId(Uuid::nil()));
        let mut news = agency.known.subscribe();
        let since = {
            let mut asked = locked(&agency.asked);
            if asked.reading.is_none() && asked.at.is_none_or(|t| now - t >= ttl) {
                *asked = Asked {
                    at: Some(now),
                    reading: Some(Instant::now()),
                };
                start(agency.clone(), read(self.state.clone(), agency.clone()));
            }
            asked.reading
        };
        // From when the read began, not from now: a database that hangs costs each reader the wait once at most.
        if let Some(left) = since.and_then(|t| wait.checked_sub(t.elapsed())) {
            let _ = tokio::time::timeout(left, news.changed()).await;
        }
        agency.known.borrow().clone()
    }
}

/// Runs `read` in a task of its own. One that stops half way (a panic) is over too: the agency is read again in its time.
fn start(agency: Arc<Agency>, read: impl Future<Output = ()> + Send + 'static) {
    tokio::spawn(async move {
        if tokio::spawn(read).await.is_err() {
            locked(&agency.asked).reading = None;
        }
    });
}

/// Reads the agency's published palette and keeps it. A failure keeps what was known.
async fn read(state: Shared, agency: Arc<Agency>) {
    let c = RequestCtx::system(agency.tenant, Cause::Flow);
    let got = state.kernel.setting(&c, PALETTE).await;
    let palette = got.map(|v| Palette::of(&v).unwrap_or_default());
    agency.known.send_modify(|known| {
        // With the news: whoever finds no read under way finds what it brought.
        locked(&agency.asked).reading = None;
        let Ok(own) = palette else { return };
        if known.as_ref().is_some_and(|k| k.palette == own) {
            return;
        }
        let drawable = own != Palette::default() && own.check(&state.manifest.theme).is_ok();
        *known = drawable.then(|| {
            Arc::new(Chosen {
                palette: own,
                files: Mutex::default(),
            })
        });
    });
}

/// Nothing held under these locks can stop half way: a poisoned one holds a whole value.
fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A built theme file with its colours drawn from `pack` and `own`: every colour, not only the changed ones, since
/// the palette was checked over the pack's look and not over colours a build set itself. None for another file.
fn coloured(built: &[u8], own: &Palette, pack: &Theme) -> Option<Vec<u8>> {
    let mut file: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(built).ok()?;
    let mode = |k: &str| file.get(k).and_then(|v| v.as_str()).map(String::from);
    let (scheme, size) = (mode("mode.scheme")?, mode("mode.size"));
    for (token, colour) in own.colours(pack, &scheme, size.as_deref()) {
        if let Some(v) = file.get_mut(token) {
            *v = colour.into();
        }
    }
    serde_json::to_vec(&file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_read_that_panics_is_over() {
        let agency = Arc::new(Agency {
            tenant: TenantId(Uuid::nil()),
            asked: Mutex::new(Asked {
                at: None,
                reading: Some(Instant::now()),
            }),
            known: watch::Sender::new(None),
        });
        start(agency.clone(), async { panic!("planted") });
        let over = async {
            while locked(&agency.asked).reading.is_some() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let over = tokio::time::timeout(Duration::from_secs(5), over).await;
        assert!(over.is_ok(), "NEVER READ AGAIN after one panic");
    }
}
