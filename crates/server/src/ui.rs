//! The product web app: the renderer of `spikes/s4-ui` built for ONE tenant (`npm run build:app -- --tenant <name>`:
//! its screen documents, theme and query declarations, from the tenant's UI config in a directory, so an agency's
//! wording stays in its private pack; no rows, no mock access answers, no other tenant), served as static files under
//! `/app/` from the directory `AP_UI_DIR` names. Unset or empty: no app, and every `/app` path answers like an unknown
//! route. The app reads its data from `/v1` with the reader's token, under the same access checks as any client.
//!
//! The directory is read once, at start-up, into memory (the build is small and does not change while the server
//! runs): its regular files whose path has no hidden segment (a leading `.`); symbolic links are not followed, so
//! nothing outside it is ever served. A request is a lookup of its decoded path among those files: there is no file
//! system access per request, which matters because `/app` is anonymous and the edge does not count requests
//! without a token. A path that names no file (an app route is a hash, never a path) answers `route.not_found`.
//! HTML answers carry a Content-Security-Policy that allows only the app's own files.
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

/// The most files and bytes a build may hold (far above a renderer build; a mistaken directory fails at start-up).
const MAX_FILES: usize = 10_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024;

const CSP: &str = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'";

/// The app's files in memory: path under the directory (`/`-separated) to bytes.
#[derive(Debug, Default)]
pub struct Snapshot {
    files: HashMap<String, Bytes>,
}

impl Snapshot {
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

/// The build `AP_UI_DIR` names, read once; `None` when unset, empty or unusable (said once on stderr, naming the
/// variable, never its value).
static APP: LazyLock<Option<Arc<Snapshot>>> = LazyLock::new(|| {
    let dir = std::env::var_os("AP_UI_DIR").filter(|v| !v.is_empty())?;
    match Snapshot::load(Path::new(&dir)) {
        Ok(s) => Some(Arc::new(s)),
        Err(why) => {
            eprintln!("AP_UI_DIR is set but cannot be served ({why}): no app under /app");
            None
        }
    }
});

/// The app's routes, serving the build `AP_UI_DIR` names.
pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    routes_at(APP.clone())
}

/// The app's routes over `app` (none: every app path is an unknown route).
pub fn routes_at<S: Clone + Send + Sync + 'static>(app: Option<Arc<Snapshot>>) -> Router<S> {
    let (a, b, c) = (app.clone(), app.clone(), app);
    Router::new()
        .route(
            "/app",
            get(move || async move {
                match a {
                    Some(_) => Redirect::permanent("/app/").into_response(),
                    None => not_found(),
                }
            }),
        )
        .route(
            "/app/",
            get(move || async move { serve(b.as_deref(), "index.html") }),
        )
        .route(
            "/app/{*path}",
            // the raw path, decoded here: an undecodable one is an unknown route, not the extractor's 400
            get(move |uri: Uri| async move {
                match uri.path().strip_prefix("/app/").and_then(decode) {
                    Some(p) => serve(c.as_deref(), &p),
                    None => not_found(),
                }
            }),
        )
}

fn not_found() -> Response {
    Problem(PortError::Refused(Reason::new("route.not_found"))).into_response()
}

/// A percent-decoded path, or `None` when it is no UTF-8 text or holds a NUL.
fn decode(raw: &str) -> Option<String> {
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
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        _ => "application/octet-stream",
    }
}

fn file_response(bytes: Bytes, name: &str) -> Response {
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
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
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
        routes_at::<()>(app)
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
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
}
