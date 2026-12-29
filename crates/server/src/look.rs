//! The agency's own look in the app it opens, with no new build and on the signed-out page too: the files of a build
//! under `theme/<name>/` (`crate::ui`) are answered from what the agency published.
//! - Its colours (`brand.palette`): the theme files get every colour drawn from the pack's look and the palette. Without
//!   a palette, or with one that has become unreadable over a newer pack's look, a file is answered as built; so is
//!   every theme file of a build whose look comes from another pack than this server's, where the palette was never
//!   checked.
//! - Its logos and tab icon (`brand.pictures`): `brand.json` names them in place of the built ones, each under its own
//!   digest (`theme/<name>/logo/<sha-256>.<ext>`), and only those published are answered.
//!
//! These files are asked without a sign-in, so the database is never asked by a request itself: a task of its own reads
//! an agency's look, one at a time and at most once per `ui.look_cache_seconds`, whoever asks, leaves or comes back.
//! A request waits for it no longer than `ui.look_wait_ms`, then takes what was last read, or the file as built. A read
//! that fails changes nothing; an agency suspended or gone is answered as built.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Cause, ConfigKey, PortError, PortResult, RequestCtx, Settings, TenantId, Uuid};
use manifest::FileKind;
use manifest::theme::{LOGOS, Palette, Pictures, Theme};
use tokio::sync::watch;

use crate::Shared;
use crate::ui::{Mount, Snapshot, decode, file_response, not_found};

const PALETTE: ConfigKey = ConfigKey("brand.palette");
const PICTURES: ConfigKey = ConfigKey("brand.pictures");
const BRAND: &str = "brand.json";
const CACHE_SECONDS: ConfigKey = ConfigKey("ui.look_cache_seconds");
const WAIT_MS: ConfigKey = ConfigKey("ui.look_wait_ms");

/// What an agency chose, and its files drawn so far: no more than the build holds.
struct Chosen {
    palette: Palette,
    /// Whether the palette is drawn: it is one, over the look it was checked on, and still readable there.
    drawable: bool,
    pictures: Pictures,
    /// The published pictures by their file's name, `<sha-256>.<ext>`.
    logos: HashMap<String, Bytes>,
    files: Mutex<HashMap<String, Bytes>>,
}

/// One agency of the build.
struct Agency {
    tenant: TenantId,
    /// Its build's look is this server's pack's.
    ours: bool,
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
        let agency = Agency {
            tenant: TenantId(tenant),
            ours,
            asked: Mutex::default(),
            known: watch::Sender::new(None),
        };
        Some((name.to_string(), Arc::new(agency)))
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
    let read = matches!(*req.method(), Method::GET | Method::HEAD);
    let Some(path) = path.filter(|_| read) else {
        return next.run(req).await;
    };
    match look.file(&path).await {
        Some(body) => file_response(body, &path),
        // The usager app would answer its page for a path it does not know.
        None if look.logo(&path).is_some() => not_found(),
        None => next.run(req).await,
    }
}

impl Look {
    /// The agency and the file's name of a path to an uploaded picture.
    fn logo<'p>(&self, path: &'p str) -> Option<(&Arc<Agency>, &'p str)> {
        let (name, file) = path.strip_prefix("theme/")?.split_once("/logo/")?;
        Some((self.agencies.get(name)?, file))
    }

    /// The file at `path` in its agency's own look; none: as built.
    async fn file(&self, path: &str) -> Option<Bytes> {
        if let Some((agency, file)) = self.logo(path) {
            return self.chosen(agency).await?.logos.get(file).cloned();
        }
        let (name, file) = path.strip_prefix("theme/")?.split_once('/')?;
        let agency = self.agencies.get(name)?;
        let built = self.app.file(path)?;
        let chosen = self.chosen(agency).await?;
        let kept = |f: &Mutex<HashMap<_, Bytes>>| locked(f).get(path).cloned();
        if let Some(done) = kept(&chosen.files) {
            return Some(done);
        }
        let done = if file == BRAND {
            chosen.branded(&built, name)?
        } else if chosen.drawable {
            coloured(&built, &chosen.palette, &self.state.manifest.theme)?
        } else {
            return None;
        };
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

/// Reads what the agency published and keeps it. A failure keeps what was known; an agency that is no longer served
/// has nothing of its own.
async fn read(state: Shared, agency: Arc<Agency>) {
    let known = agency.known.borrow().clone();
    let got = match published(&state, &agency, known.as_deref()).await {
        Err(PortError::Forbidden) => Ok(Some(None)),
        got => got,
    };
    agency.known.send_modify(|known| {
        // With the news: whoever finds no read under way finds what it brought.
        locked(&agency.asked).reading = None;
        if let Ok(Some(own)) = got {
            *known = own.map(Arc::new);
        }
    });
}

/// What the agency published (none: nothing of its own); none at all when it is what is `known`. The pictures' bytes
/// are read only when others are named.
async fn published(
    state: &Shared,
    agency: &Agency,
    known: Option<&Chosen>,
) -> PortResult<Option<Option<Chosen>>> {
    let c = RequestCtx::system(agency.tenant, Cause::Flow);
    let palette = Palette::of(&state.kernel.setting(&c, PALETTE).await?).unwrap_or_default();
    let named = Pictures::of(&state.kernel.setting(&c, PICTURES).await?).unwrap_or_default();
    if known.is_some_and(|k| k.palette == palette && k.pictures == named) {
        return Ok(None);
    }
    let (pictures, logos) = match known {
        Some(k) if k.pictures == named => (named, k.logos.clone()),
        _ if named == Pictures::default() => (named, HashMap::new()),
        _ => {
            let (named, all) = state.kernel.published_pictures(agency.tenant).await?;
            let logo = |p: kernel::Picture| Some((file_name(&p)?, Bytes::from(p.bytes)));
            (named, all.into_iter().filter_map(logo).collect())
        }
    };
    let own = palette != Palette::default() || pictures != Pictures::default();
    Ok(Some(own.then(|| Chosen {
        drawable: agency.ours
            && palette != Palette::default()
            && palette.check(&state.manifest.theme).is_ok(),
        palette,
        pictures,
        logos,
        files: Mutex::default(),
    })))
}

/// The name a picture is served under.
fn file_name(p: &kernel::Picture) -> Option<String> {
    let ext = match p.kind {
        FileKind::Png => "png",
        FileKind::Jpeg => "jpg",
        FileKind::Webp => "webp",
        _ => return None,
    };
    Some(format!("{}.{ext}", p.sha256))
}

impl Chosen {
    /// A built `brand.json` with the agency's own logos and tab icon, by scheme; the rest (fonts, call backgrounds)
    /// and every place it chose nothing for stay as built.
    fn branded(&self, built: &[u8], name: &str) -> Option<Vec<u8>> {
        if self.pictures == Pictures::default() {
            return None;
        }
        let url = |sha: &String| {
            let file = self.logos.keys().find(|f| f.starts_with(sha.as_str()))?;
            Some(serde_json::Value::from(format!("theme/{name}/logo/{file}")))
        };
        let mut brand: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(built).ok()?;
        for (scheme, look) in &mut brand {
            for place in LOGOS {
                if let Some(u) = self.pictures.logo(place, scheme).and_then(url) {
                    look.get_mut("logo")?
                        .as_object_mut()?
                        .insert(place.into(), u);
                }
            }
            if let Some(u) = self.pictures.favicon.as_ref().and_then(url) {
                look.as_object_mut()?.insert("favicon".into(), u);
            }
        }
        serde_json::to_vec(&brand).ok()
    }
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
            ours: true,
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
