//! The product web app: the renderer of `spikes/s4-ui` built for ONE tenant (`npm run build:app -- --tenant <name>`:
//! its screen documents, theme and query declarations, from the tenant's UI config in a directory, so an agency's
//! wording stays in its private pack; no rows, no mock access answers, no other tenant), served as static files under
//! `/app/` from the directory `AP_UI_DIR` names. Unset or empty: no app, and every `/app` path answers like an unknown
//! route. The app reads its data from `/v1` with the reader's token, under the same access checks as any client.
//!
//! The directory is read once, at start-up, into memory (the build does not change while the server runs; a
//! tenant's build holds one document per page, size class and language, a few hundred MB for a large tenant): its
//! regular files whose path has no hidden segment (a leading `.`); symbolic links are not followed, so nothing outside
//! it is ever served. A request is a lookup of its decoded path among those files: there is no file
//! system access per request, which matters because `/app` is anonymous and the edge does not count requests
//! without a token. A path that names no file (an app route is a hash, never a path) answers `route.not_found`.
//! HTML answers carry a Content-Security-Policy that allows only the app's own files.
//!
//! The usager app (spikes/s4-ui/native, `npm run build:native -- --tenant <name>`: the Expo web export of one tenant,
//! built with its base URL at `/app/native`) is mounted the same way under `/app/native/` from `AP_NATIVE_DIR`, with one
//! difference: Expo Router routes by path, so a path that names no file and could be an app route (no hidden or empty
//! segment, not under the bundler's `_expo/` or `assets/`) answers the app's page, and the app opens that route.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use kernel_api::{PortError, Reason};

use crate::Problem;

/// The most files and bytes a build may hold: about three times the files and twice the bytes of the largest tenant
/// build measured (6 900 page documents, 269 MB, 27 Dec), so a mistaken directory (a home or root folder) still
/// fails at start-up.
const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

// Images: the app's own, and the `data:` URLs the app makes of a file it read with the caller's token (a person's
// picture, k-person-picture); never another origin, which would learn who looks at what.
const CSP: &str = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:";

/// The policy of an HTML answer without a browser sign-in (`page_csp(None)`). Read once: the video service is set
/// at start-up.
static PAGE_CSP: LazyLock<HeaderValue> = LazyLock::new(|| {
    HeaderValue::from_str(&page_csp(None)).unwrap_or_else(|_| HeaderValue::from_static(CSP))
});

/// The app's files in memory: path under the directory (`/`-separated) to bytes.
#[derive(Debug, Default)]
pub struct Snapshot {
    files: HashMap<String, Bytes>,
}

impl Snapshot {
    /// The bytes of one file of the build, shared.
    pub(crate) fn file(&self, path: &str) -> Option<Bytes> {
        self.files.get(path).cloned()
    }

    /// The files under `prefix`, by their path under it.
    pub(crate) fn under(&self, prefix: &str) -> impl Iterator<Item = (&str, &Bytes)> {
        let files = self.files.iter();
        files.filter_map(move |(p, b)| Some((p.strip_prefix(prefix)?, b)))
    }

    /// Reads the build in `dir`, or why it cannot be served.
    pub fn load(dir: &Path) -> Result<Snapshot, String> {
        Self::load_within(dir, MAX_FILES, MAX_BYTES)
    }

    /// Reads the build in `dir`, refusing more than `max_files` files or `max_bytes` bytes; a file's size is checked
    /// before it is read, so nothing past the cap is ever read into memory.
    fn load_within(dir: &Path, max_files: usize, max_bytes: u64) -> Result<Snapshot, String> {
        let too_big = || format!("more than {max_files} files or {max_bytes} bytes");
        let mut s = Snapshot::default();
        let mut bytes = 0u64;
        let mut stack = vec![(dir.to_path_buf(), String::new())];
        while let Some((d, prefix)) = stack.pop() {
            let entries = std::fs::read_dir(&d).map_err(|e| e.to_string())?;
            for e in entries {
                let e = e.map_err(|e| e.to_string())?;
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                // never followed: a link could lead out of the directory
                let kind = e.file_type().map_err(|e| e.to_string())?;
                let rel = format!("{prefix}{name}");
                if kind.is_dir() {
                    stack.push((e.path(), format!("{rel}/")));
                } else if kind.is_file() {
                    // the size first: a file past the cap is never read into memory
                    let len = e.metadata().map_err(|e| e.to_string())?.len();
                    if bytes + len > max_bytes {
                        return Err(too_big());
                    }
                    let b = std::fs::read(e.path()).map_err(|e| e.to_string())?;
                    bytes += b.len() as u64;
                    s.files.insert(rel, Bytes::from(b));
                    if s.files.len() > max_files || bytes > max_bytes {
                        return Err(too_big());
                    }
                }
            }
        }
        if !s.files.contains_key("index.html") {
            return Err("no index.html".into());
        }
        Ok(s)
    }
}

/// Where a build is mounted: the web app (hash routes, under /app: a path is a file or nothing) or the usager app (the
/// Expo web export, under /app/native: path routes, so an unknown path that could be an app route answers its page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mount {
    Web,
    Native,
}

impl Mount {
    /// The mount's path (its routes are this, this with `/`, and every path under it).
    pub fn prefix(self) -> &'static str {
        match self {
            Mount::Web => "/app",
            Mount::Native => "/app/native",
        }
    }

    fn path_routes(self) -> bool {
        self == Mount::Native
    }
}

/// The build in the directory `var` names, or `None` when unset, empty or unusable (said once on stderr, naming the
/// variable, never its value).
fn load_var(var: &str, dir: Option<std::ffi::OsString>, at: &str) -> Option<Arc<Snapshot>> {
    let dir = dir.filter(|v| !v.is_empty())?;
    match Snapshot::load(Path::new(&dir)) {
        Ok(s) => Some(Arc::new(s)),
        Err(why) => {
            eprintln!("{var} is set but cannot be served ({why}): no app under {at}");
            None
        }
    }
}

/// The builds `AP_UI_DIR` and `AP_NATIVE_DIR` name, each read once.
static APP: LazyLock<Option<Arc<Snapshot>>> = LazyLock::new(|| {
    load_var(
        "AP_UI_DIR",
        std::env::var_os("AP_UI_DIR"),
        Mount::Web.prefix(),
    )
});
static NATIVE_APP: LazyLock<Option<Arc<Snapshot>>> = LazyLock::new(|| {
    load_var(
        "AP_NATIVE_DIR",
        std::env::var_os("AP_NATIVE_DIR"),
        Mount::Native.prefix(),
    )
});

/// The builds a server serves.
#[derive(Clone, Default)]
pub struct Builds {
    pub web: Option<Arc<Snapshot>>,
    pub native: Option<Arc<Snapshot>>,
}

impl Builds {
    /// The builds `AP_UI_DIR` and `AP_NATIVE_DIR` name.
    pub fn from_env() -> Self {
        Builds {
            web: APP.clone(),
            native: NATIVE_APP.clone(),
        }
    }
}

/// The web app's routes, with the browser sign-in settings (`crate::web_signin`), and the usager app's, with its own
/// (`crate::web_signin::for_native`: through the web app when it is served); their theme files in each agency's own
/// look (`crate::look`).
pub fn routes(builds: &Builds, state: &crate::Shared) -> Router<crate::Shared> {
    let web = Some(crate::web_signin::WEB.clone());
    let native = crate::web_signin::for_native(
        &crate::web_signin::WEB,
        builds.web.is_some(),
        cfg!(feature = "testkit"),
    );
    let mounted = |mount, app: &Option<Arc<Snapshot>>, signin| {
        let r = routes_with(mount, app.clone(), signin);
        crate::look::drawn(r, mount, app.clone(), state)
    };
    mounted(Mount::Web, &builds.web, web).merge(mounted(
        Mount::Native,
        &builds.native,
        Some(native),
    ))
}

/// The routes of `mount` over `app` (none: every path under it is an unknown route). Each mount's paths are written
/// out (crates/fitness/tests/routes.rs reads them against routes.yaml).
pub fn routes_at<S: Clone + Send + Sync + 'static>(
    mount: Mount,
    app: Option<Arc<Snapshot>>,
) -> Router<S> {
    routes_with(mount, app, None)
}

/// `routes_at`, and the browser sign-in (`crate::web_signin`): `<mount>/signin.json` answers the server's document
/// (`None`: the build's own file); for the web app, and with a sign-in on, the pages' CSP lets them call the identity
/// provider's origin and no other (`page_csp`).
pub fn routes_with<S: Clone + Send + Sync + 'static>(
    mount: Mount,
    app: Option<Arc<Snapshot>>,
    signin: Option<crate::web_signin::WebSignIn>,
) -> Router<S> {
    let (a, b, c, d) = (app.clone(), app.clone(), app.clone(), app);
    match mount {
        Mount::Web => {
            let connect = signin.as_ref().and_then(|w| w.connect.clone());
            let doc = signin.map(|w| w.doc);
            let r = Router::new()
                .route("/app", get(move || to_root(mount, a)))
                .route("/app/signin.json", get(move || signin_settings(d, doc)))
                .route("/app/", get(move || page(b)))
                .route("/app/{*path}", get(move |uri: Uri| under(mount, c, uri)));
            match connect.map(|o| HeaderValue::from_str(&page_csp(Some(&o)))) {
                Some(Ok(csp)) => {
                    r.layer(axum::middleware::map_response(move |mut res: Response| {
                        let csp = csp.clone();
                        async move {
                            // only the answers that carry a CSP (the HTML pages) get the wider one
                            if res.headers().contains_key(header::CONTENT_SECURITY_POLICY) {
                                res.headers_mut()
                                    .insert(header::CONTENT_SECURITY_POLICY, csp);
                            }
                            res
                        }
                    }))
                }
                Some(Err(_)) => {
                    eprintln!(
                        "browser sign-in: the identity origin is not a header value; the CSP is unchanged"
                    );
                    r
                }
                None => r,
            }
        }
        Mount::Native => Router::new()
            .route("/app/native", get(move || to_root(mount, a)))
            .route(
                "/app/native/signin.json",
                get(move || signin_settings(d, signin.map(|w| w.doc))),
            )
            .route("/app/native/", get(move || page(b)))
            .route(
                "/app/native/{*path}",
                get(move |uri: Uri| under(mount, c, uri)),
            ),
    }
}

/// The pages' CSP: only the app's own files, plus calls (`connect-src`) to what is configured and nothing else: with
/// a browser sign-in, the identity provider's origin (to trade the sign-in code for a token); with a video service,
/// its server (the call block joins its rooms in the page), and WebAssembly compiled from the app's own files
/// (`'wasm-unsafe-eval'`: the call's background, row k-call-controls, runs MediaPipe's wasm; it allows no JavaScript
/// from strings). Every HTML answer carries it.
pub fn page_csp(connect: Option<&str>) -> String {
    page_policy(connect, &crate::api::video::browser_sources())
}

/// `CSP`, plus `connect-src 'self'` with the identity origin and the video sources, each only when given; with a
/// video service, `script-src 'self' 'wasm-unsafe-eval'` (scripts stay the app's own).
fn page_policy(identity: Option<&str>, video: &[String]) -> String {
    let sources: Vec<&str> = identity
        .into_iter()
        .chain(video.iter().map(String::as_str))
        .collect();
    let mut p = CSP.to_string();
    if !video.is_empty() {
        p.push_str("; script-src 'self' 'wasm-unsafe-eval'");
    }
    if !sources.is_empty() {
        p.push_str(&format!("; connect-src 'self' {}", sources.join(" ")));
    }
    p
}

/// The mount's own path goes to the mount with a `/`, so the app's relative URLs resolve under it.
async fn to_root(mount: Mount, app: Option<Arc<Snapshot>>) -> Response {
    match app {
        Some(_) => Redirect::permanent(&format!("{}/", mount.prefix())).into_response(),
        None => not_found(),
    }
}

/// The server's sign-in document, or (none) the build's file. Only with a build: without one, every `/app` path is an
/// unknown route.
async fn signin_settings(app: Option<Arc<Snapshot>>, signin: Option<Bytes>) -> Response {
    match (app.as_deref(), signin) {
        (Some(_), Some(doc)) => file_response(doc, "signin.json"),
        (a, _) => serve(a, "signin.json"),
    }
}

async fn page(app: Option<Arc<Snapshot>>) -> Response {
    serve(app.as_deref(), "index.html")
}

/// A path under the mount: its file; in a path-routed app, a path that names no file but could be an app route
/// answers the app's page. The raw path, decoded here: an undecodable one is an unknown route, not the extractor's 400.
async fn under(mount: Mount, app: Option<Arc<Snapshot>>, uri: Uri) -> Response {
    let rel = uri
        .path()
        .strip_prefix(mount.prefix())
        .and_then(|p| p.strip_prefix('/'));
    match rel.and_then(decode) {
        Some(p) => match app.as_deref() {
            Some(a) if mount.path_routes() && !a.files.contains_key(&p) && app_route(&p) => {
                serve(Some(a), "index.html")
            }
            a => serve(a, &p),
        },
        None => not_found(),
    }
}

/// Whether `path` could be a route of a path-routed app: no empty or hidden segment (so no `..`), and not under the
/// directories of the bundler's own files (a missing script is a missing file, never the page).
fn app_route(path: &str) -> bool {
    !path
        .split('/')
        .any(|s| s.is_empty() || s.starts_with('.') || s.contains('\\'))
        && !matches!(path.split('/').next(), Some("_expo" | "assets"))
}

pub(crate) fn not_found() -> Response {
    Problem(PortError::Refused(Reason::new("route.not_found"))).into_response()
}

/// A percent-decoded path, or `None` when it is no UTF-8 text or holds a NUL.
pub(crate) fn decode(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().filter(|s| !s.contains('\0'))
}

fn serve(app: Option<&Snapshot>, path: &str) -> Response {
    match app.and_then(|a| a.files.get(path)) {
        // shared, not copied: a clone of the bytes read at start-up
        Some(bytes) => file_response(bytes.clone(), path),
        None => not_found(),
    }
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        // a pack's media files under assets/ (G-PCB-9: the app build copies `<pack>/media/`, media types only)
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("vtt") => "text/vtt; charset=utf-8",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        // MediaPipe's wasm for the call's background (row k-call-controls): streamed compilation needs its own type
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

pub(crate) fn file_response(bytes: Bytes, name: &str) -> Response {
    let mut r = (StatusCode::OK, bytes).into_response();
    let h = r.headers_mut();
    let html = name.ends_with(".html");
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(name)),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if html {
        h.insert(header::CONTENT_SECURITY_POLICY, PAGE_CSP.clone());
    }
    // the build names its scripts and styles by content; the page and the documents change with the next build
    let cache = if html || name.ends_with(".json") {
        "no-cache"
    } else {
        "public, max-age=3600"
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use std::path::PathBuf;
    use tower::ServiceExt;

    /// A throw-away app build, with hidden files in it, a file outside it and a link out of it.
    fn app_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ui-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for sub in ["app/assets", "app/docs/t", "app/.git"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
        }
        std::fs::write(d.join("app/index.html"), "<html>app</html>").unwrap();
        std::fs::write(d.join("app/assets/main-abc.js"), "js").unwrap();
        std::fs::write(d.join("app/docs/t/x.json"), "{}").unwrap();
        std::fs::write(d.join("app/.env"), "hidden").unwrap();
        std::fs::write(d.join("app/.git/config"), "hidden").unwrap();
        std::fs::write(d.join("secret.txt"), "outside").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.join("secret.txt"), d.join("app/link.txt")).unwrap();
            std::os::unix::fs::symlink(&d, d.join("app/up")).unwrap();
        }
        d
    }

    fn snapshot(tag: &str) -> Option<Arc<Snapshot>> {
        Some(Arc::new(Snapshot::load(&app_dir(tag).join("app")).unwrap()))
    }

    async fn get_at(app: Option<Arc<Snapshot>>, uri: &str) -> Response {
        get_in(routes_at::<()>(Mount::Web, app), uri).await
    }

    async fn get_in(r: Router<()>, uri: &str) -> Response {
        r.oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn body(r: Response) -> String {
        String::from_utf8(to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap()
    }

    fn hdr(r: &Response, h: header::HeaderName) -> String {
        r.headers()
            .get(h)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default()
    }

    #[test]
    fn a_configured_video_service_is_the_only_connection_a_page_gains() {
        let lk = [
            "wss://lk.example.test".to_string(),
            "https://lk.example.test".to_string(),
        ];
        assert_eq!(
            page_policy(None, &[]),
            CSP,
            "nothing configured: the app's own files only"
        );
        assert_eq!(
            page_policy(None, &lk),
            format!(
                "{CSP}; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' wss://lk.example.test https://lk.example.test"
            ),
            "CALL PAGE MAY CONNECT ELSEWHERE: only the configured video service is added"
        );
        assert_eq!(
            page_policy(Some("https://id.example.test"), &lk),
            format!(
                "{CSP}; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https://id.example.test wss://lk.example.test https://lk.example.test"
            ),
            "SIGN-IN AND CALL SOURCES NOT BOTH KEPT: the identity origin and the video server, and nothing else"
        );
        // WebAssembly only with a video service: the call's background is its only user
        assert_eq!(
            page_policy(Some("https://id.example.test"), &[]),
            format!("{CSP}; connect-src 'self' https://id.example.test"),
            "WASM ALLOWED WITHOUT A VIDEO SERVICE"
        );
    }

    /// k-person-picture: a page draws images of its own and the `data:` URLs of files it read with the caller's
    /// token, and none from another origin, whatever else is configured.
    #[test]
    fn a_page_draws_its_own_images_and_none_from_elsewhere() {
        let lk = ["https://lk.example.test".to_string()];
        for p in [
            page_policy(None, &[]),
            page_policy(Some("https://id.example.test"), &lk),
        ] {
            let img: Vec<&str> = p
                .split("; ")
                .filter(|d| d.starts_with("img-src "))
                .collect();
            assert_eq!(
                img,
                ["img-src 'self' data:"],
                "A PAGE DRAWS ITS OWN IMAGES ONLY: {p}"
            );
        }
    }

    #[tokio::test]
    async fn serves_the_app_and_its_files_with_their_headers() {
        let app = snapshot("serve");
        let r = get_at(app.clone(), "/app/").await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(hdr(&r, header::CONTENT_TYPE), "text/html; charset=utf-8");
        assert_eq!(hdr(&r, header::CONTENT_SECURITY_POLICY), CSP);
        assert_eq!(hdr(&r, header::REFERRER_POLICY), "no-referrer");
        assert_eq!(body(r).await, "<html>app</html>");
        let r = get_at(app.clone(), "/app/assets/main-abc.js").await;
        assert_eq!(
            hdr(&r, header::CONTENT_TYPE),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            hdr(&r, header::CONTENT_SECURITY_POLICY),
            "",
            "a policy for documents only"
        );
        assert_eq!(body(r).await, "js");
        assert_eq!(
            get_at(app.clone(), "/app/docs/t/x.json").await.status(),
            StatusCode::OK
        );
        // the app routes by hash: a path is a file or nothing
        assert_eq!(
            get_at(app.clone(), "/app/sessions").await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get_at(app.clone(), "/app/assets/gone.js").await.status(),
            StatusCode::NOT_FOUND
        );
        // /app goes to /app/, so the app's relative URLs resolve under it
        assert_eq!(hdr(&get_at(app, "/app").await, header::LOCATION), "/app/");
    }

    #[tokio::test]
    async fn the_signin_settings_come_from_the_server_never_from_the_build() {
        use crate::web_signin::WebSignIn;
        let dir = app_dir("signin");
        std::fs::write(dir.join("app/signin.json"), r#"{"token_links":true}"#).unwrap();
        let app = Some(Arc::new(Snapshot::load(&dir.join("app")).unwrap()));
        let on = |app: Option<Arc<Snapshot>>, s: Option<WebSignIn>| {
            routes_with::<()>(Mount::Web, app, s)
        };
        let w = WebSignIn {
            doc: Bytes::from_static(br#"{"client_id":"web-app"}"#),
            connect: Some("https://id.example.test".into()),
        };
        let r = get_in(on(app.clone(), Some(w.clone())), "/app/signin.json").await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(hdr(&r, header::CONTENT_TYPE), "application/json");
        assert_eq!(hdr(&r, header::CACHE_CONTROL), "no-cache");
        assert_eq!(hdr(&r, header::X_CONTENT_TYPE_OPTIONS), "nosniff");
        assert_eq!(
            hdr(&r, header::CONTENT_SECURITY_POLICY),
            "",
            "a JSON answer carries no CSP"
        );
        assert_eq!(
            body(r).await,
            r#"{"client_id":"web-app"}"#,
            "the server's settings"
        );
        let r = get_in(
            on(app.clone(), Some(WebSignIn::off(false))),
            "/app/signin.json",
        )
        .await;
        assert_eq!(
            body(r).await,
            "{}",
            "a product build without sign-in: no links, whatever the build ships"
        );
        let r = get_in(on(None, Some(w)), "/app/signin.json").await;
        assert_eq!(
            r.status(),
            StatusCode::NOT_FOUND,
            "no build: no app, settings or not"
        );
    }

    #[tokio::test]
    async fn the_usager_app_answers_its_sign_in_settings_never_the_builds() {
        use crate::web_signin::WebSignIn;
        let dir = app_dir("native-signin");
        std::fs::write(dir.join("app/signin.json"), r#"{"token_links":true}"#).unwrap();
        let app = Some(Arc::new(Snapshot::load(&dir.join("app")).unwrap()));
        let w = WebSignIn {
            doc: Bytes::from_static(br#"{"client_id":"web-app"}"#),
            connect: None,
        };
        let r = routes_with::<()>(Mount::Native, app.clone(), Some(w));
        let s = get_in(r.clone(), "/app/native/signin.json").await;
        assert_eq!(hdr(&s, header::CONTENT_TYPE), "application/json");
        assert_eq!(
            body(s).await,
            r#"{"client_id":"web-app"}"#,
            "the usager app's settings are the server's"
        );
        assert_eq!(
            hdr(
                &get_in(r, "/app/native/").await,
                header::CONTENT_SECURITY_POLICY
            ),
            CSP
        );
        let off = routes_with::<()>(Mount::Native, app, Some(WebSignIn::off(false)));
        assert_eq!(
            body(get_in(off, "/app/native/signin.json").await).await,
            "{}",
            "a product build of the usager app takes no sign-in link, whatever the build ships"
        );
        let none = routes_with::<()>(Mount::Native, None, Some(WebSignIn::off(true)));
        assert_eq!(
            get_in(none, "/app/native/signin.json").await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn with_a_sign_in_the_pages_may_call_the_providers_origin_and_no_other() {
        use crate::web_signin::WebSignIn;
        let app = snapshot("csp");
        let w = WebSignIn {
            doc: Bytes::from_static(b"{}"),
            connect: Some("https://id.example.test".into()),
        };
        let r = routes_with::<()>(Mount::Web, app.clone(), Some(w));
        let open = format!("{CSP}; connect-src 'self' https://id.example.test");
        for uri in ["/app/", "/app/index.html"] {
            let p = get_in(r.clone(), uri).await;
            assert_eq!(
                hdr(&p, header::CONTENT_SECURITY_POLICY),
                open,
                "the page's CSP adds exactly the provider's origin: {uri}"
            );
        }
        assert_eq!(
            hdr(
                &get_in(r, "/app/assets/main-abc.js").await,
                header::CONTENT_SECURITY_POLICY
            ),
            ""
        );
        let off = routes_with::<()>(Mount::Web, app, Some(WebSignIn::off(true)));
        assert_eq!(
            hdr(&get_in(off, "/app/").await, header::CONTENT_SECURITY_POLICY),
            CSP,
            "no sign-in: the closed CSP"
        );
    }

    #[tokio::test]
    async fn nothing_outside_the_directory_or_hidden_in_it_is_served() {
        let app = snapshot("walls");
        for uri in [
            "/app/../secret.txt",
            "/app/%2e%2e/secret.txt",
            "/app/assets/..%2f..%2fsecret.txt",
            "/app/.env",
            "/app/.git/config",
            "/app/%2egit/config",
            "/app/assets//main-abc.js",
            "/app/assets/%5c..%5csecret.txt",
            "/app/index.html%00.js",
            "/app/%ff",
            "/app/link.txt",
            "/app/up/secret.txt",
            "/app/up/app/index.html",
        ] {
            let r = get_at(app.clone(), uri).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND, "{uri}");
            let b = body(r).await;
            assert!(b.contains("route.not_found"), "{uri}: {b}");
        }
    }

    #[tokio::test]
    async fn without_a_build_the_app_is_an_unknown_route() {
        for uri in ["/app", "/app/", "/app/assets/main-abc.js"] {
            let r = get_at(None, uri).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(body(r).await.contains("route.not_found"), "{uri}");
        }
        // a directory with no app page is no build
        let d = app_dir("empty");
        assert!(Snapshot::load(&d.join("app/assets")).is_err());
        assert!(Snapshot::load(&d.join("nowhere")).is_err());
    }

    /// Both mounts as the server merges them: the web app over `web`, the usager app over `native`.
    fn both(web: Option<Arc<Snapshot>>, native: Option<Arc<Snapshot>>) -> Router<()> {
        routes_at::<()>(Mount::Web, web).merge(routes_at(Mount::Native, native))
    }

    #[tokio::test]
    async fn the_usager_app_answers_its_page_for_its_path_routes_and_nothing_else() {
        let native = Some(Arc::new(
            Snapshot::load(&native_dir("routes").join("app")).unwrap(),
        ));
        let r = both(snapshot("beside"), native);
        // its files, with the same headers as the web app's
        let page = get_in(r.clone(), "/app/native/").await;
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(hdr(&page, header::CONTENT_SECURITY_POLICY), CSP);
        assert_eq!(body(page).await, "<html>native</html>");
        let js = get_in(r.clone(), "/app/native/_expo/static/js/web/entry-abc.js").await;
        assert_eq!(
            hdr(&js, header::CONTENT_TYPE),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(body(js).await, "native js");
        assert_eq!(
            hdr(&get_in(r.clone(), "/app/native").await, header::LOCATION),
            "/app/native/"
        );
        // an app route (a page, a record under it) answers the app's page, which opens it
        for uri in [
            "/app/native/page.sessions",
            "/app/native/page.report/0b5e-11",
            "/app/native/page.sessions?day=2027-03-01",
        ] {
            let p = get_in(r.clone(), uri).await;
            assert_eq!(p.status(), StatusCode::OK, "{uri}");
            assert_eq!(hdr(&p, header::CONTENT_SECURITY_POLICY), CSP, "{uri}");
            assert_eq!(body(p).await, "<html>native</html>", "{uri}");
        }
        // a missing bundler file, a hidden or empty segment, a way out: never the page, never a file outside
        for uri in [
            "/app/native/_expo/static/js/web/gone.js",
            "/app/native/assets/gone.png",
            "/app/native/.env",
            "/app/native/page.sessions/.git",
            "/app/native/a//b",
            "/app/native/../secret.txt",
            "/app/native/%2e%2e/secret.txt",
            "/app/native/x/..%2f..%2fsecret.txt",
            "/app/native/%5c..%5csecret.txt",
            "/app/native/%ff",
            "/app/native/index.html%00.js",
        ] {
            let p = get_in(r.clone(), uri).await;
            assert_eq!(p.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(body(p).await.contains("route.not_found"), "{uri}");
        }
        // a link out of the build is not followed: its path is just an app route, so the page, never the file
        for uri in ["/app/native/link.txt", "/app/native/up/secret.txt"] {
            assert_eq!(
                body(get_in(r.clone(), uri).await).await,
                "<html>native</html>",
                "{uri}"
            );
        }
        // the web app beside it is unchanged: hash routes, a path is a file or nothing
        assert_eq!(
            body(get_in(r.clone(), "/app/").await).await,
            "<html>app</html>"
        );
        assert_eq!(
            get_in(r.clone(), "/app/sessions").await.status(),
            StatusCode::NOT_FOUND
        );
        // without its build, every usager path is an unknown route, whatever the web app has
        let r = both(snapshot("alone"), None);
        for uri in ["/app/native", "/app/native/", "/app/native/page.sessions"] {
            let p = get_in(r.clone(), uri).await;
            assert_eq!(p.status(), StatusCode::NOT_FOUND, "{uri}");
            assert!(body(p).await.contains("route.not_found"), "{uri}");
        }
    }

    /// A throw-away usager build: its page, a bundler script, a hidden file and links out of it.
    fn native_dir(tag: &str) -> PathBuf {
        let d = app_dir(&format!("native-{tag}"));
        std::fs::create_dir_all(d.join("app/_expo/static/js/web")).unwrap();
        std::fs::write(d.join("app/index.html"), "<html>native</html>").unwrap();
        std::fs::write(d.join("app/_expo/static/js/web/entry-abc.js"), "native js").unwrap();
        d
    }

    #[test]
    fn a_build_past_its_caps_is_refused_before_it_is_read() {
        let d = app_dir("caps");
        let app = d.join("app");
        assert!(Snapshot::load_within(&app, 100, 1 << 20).is_ok());
        // the page alone is 16 bytes: a cap of 10 stops at its size, before any read
        let e = Snapshot::load_within(&app, 100, 10).unwrap_err();
        assert!(e.contains("10 bytes"), "{e}");
        assert!(
            Snapshot::load_within(&app, 1, 1 << 20).is_err(),
            "more files than the cap"
        );
    }

    /// The media types the app build copies from a pack's `media/` (spikes/s4-ui compiler/src/media.ts
    /// MEDIA_EXTENSIONS) each go out with their own type: under nosniff, an octet-stream video never plays.
    #[test]
    fn pack_media_types_are_served_as_media() {
        for (name, ty) in [
            ("assets/a.png", "image/png"),
            ("assets/a.jpg", "image/jpeg"),
            ("assets/a.jpeg", "image/jpeg"),
            ("assets/a.webp", "image/webp"),
            ("assets/a.gif", "image/gif"),
            ("assets/a.avif", "image/avif"),
            ("assets/v/tour.mp4", "video/mp4"),
            ("assets/v/tour.webm", "video/webm"),
            ("assets/s.ogg", "audio/ogg"),
            ("assets/s.mp3", "audio/mpeg"),
            ("assets/s.m4a", "audio/mp4"),
            ("assets/v/tour.vtt", "text/vtt; charset=utf-8"),
        ] {
            assert_eq!(content_type(name), ty, "{name}");
        }
    }

    /// The call's background files (row k-call-controls): MediaPipe's wasm with its own type (the browser compiles it
    /// as it streams only then), the model as plain bytes.
    #[test]
    fn the_call_background_files_are_served_with_their_types() {
        assert_eq!(
            content_type("mediapipe/wasm/vision_wasm_internal.wasm"),
            "application/wasm",
            "THE WASM IS NOT SERVED AS WASM"
        );
        assert_eq!(
            content_type("mediapipe/selfie_segmentation.tflite"),
            "application/octet-stream"
        );
    }
}
