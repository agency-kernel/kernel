//! `/v1/files/{entity}/{id}/{field}`: the file of one `file` field (ADR 031). PUT takes the raw bytes (the name in
//! `?name=`, display text only), GET answers them, DELETE empties the field. Access is the record's (decision 5): the
//! kernel puts and deletes through the record's update and reads through its masked read, so a hidden, unknown or
//! forbidden record or file answers 404. The upload's body limit is `files.max_bytes`, set by the edge
//! ([`crate::edge`]), not `edge.body_max_bytes`. A download is never shown in the page: an attachment, never sniffed,
//! under a sandboxing CSP. No entity or field name appears here.
use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use axum::{Json, Router};
use kernel_api::{FileAt, Files};
use manifest::FileKind;
use serde_json::json;

use crate::records::{bad_id, bp};
use crate::{Problem, Shared, ctx};

/// The route the edge gives the files limit.
pub(crate) const ROUTE: &str = "/v1/files/{entity}/{id}/{field}";
/// No script, plugin, form or frame: a file opened anyway runs nothing in the platform's origin.
const CSP: &str = "default-src 'none'; sandbox";

pub fn routes() -> Router<Shared> {
    // The literal, for the route registry's scan (GA4); the upload test fails if it and ROUTE part.
    Router::new().route(
        "/v1/files/{entity}/{id}/{field}",
        put(upload).get(download).delete(remove),
    )
}

fn at(s: &Shared, e: &str, i: &str, field: String) -> Result<FileAt, Problem> {
    Ok(FileAt {
        entity: bp(s, e)?.table.clone(),
        id: bad_id(i)?,
        field,
    })
}

async fn upload(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i, f)): Path<(String, String, String)>,
    Query(q): Query<BTreeMap<String, String>>,
    body: Bytes,
) -> Result<Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let at = at(&s, &e, &i, f)?;
    let name = q.get("name").map_or("", String::as_str);
    let m = s.kernel.put_file(&c, &at, name, body.to_vec()).await?;
    let j = json!({ "name": m.name, "type": m.kind, "size": m.size, "sha256": m.sha256 });
    Ok((StatusCode::OK, Json(j)).into_response())
}

async fn download(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i, f)): Path<(String, String, String)>,
) -> Result<Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let at = at(&s, &e, &i, f)?;
    let file = s.kernel.get_file(&c, &at).await?;
    // The kernel's type name, read back as the declared kind (an unknown one is served as plain bytes).
    let kind = serde_json::from_value(serde_json::Value::String(file.meta.kind.clone()));
    let mut r = shown(file.bytes, kind.map_or("application/octet-stream", mime));
    r.headers_mut()
        .insert(header::CONTENT_DISPOSITION, disposition(&file.meta.name));
    Ok(r)
}

pub(crate) fn mime(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Pdf => "application/pdf",
        FileKind::Png => "image/png",
        FileKind::Jpeg => "image/jpeg",
        FileKind::Webp => "image/webp",
        FileKind::Csv => "text/csv; charset=utf-8",
        FileKind::Txt => "text/plain; charset=utf-8",
    }
}

/// A stored file for its reader alone: never sniffed, kept by nobody, and running nothing.
pub(crate) fn shown(bytes: Vec<u8>, mime: &'static str) -> Response {
    let mut r = bytes.into_response();
    let hs = r.headers_mut();
    let fixed = [
        (header::CONTENT_TYPE, mime),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::CACHE_CONTROL, "private, no-store"),
    ];
    for (name, value) in fixed {
        hs.insert(name, HeaderValue::from_static(value));
    }
    r
}

async fn remove(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, i, f)): Path<(String, String, String)>,
) -> Result<Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let at = at(&s, &e, &i, f)?;
    s.kernel.delete_file(&c, &at).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `attachment`, with the display name as an RFC 8187 `filename*` (every byte outside a safe set percent-encoded, so
/// no quote, semicolon or line break reaches the header) and an ASCII `filename` fallback.
fn disposition(name: &str) -> HeaderValue {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    let ascii: String = name
        .bytes()
        .map(|b| if safe(b) { char::from(b) } else { '_' })
        .collect();
    let encoded: String = name
        .bytes()
        .map(|b| {
            if safe(b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let v = format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}");
    HeaderValue::from_str(&v).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_name_cannot_break_the_header() {
        let v = disposition("a\"; filename=x.html\r\nb é.pdf");
        let v = v.to_str().expect("ascii");
        assert_eq!(
            v,
            "attachment; filename=\"a___filename_x.html__b___.pdf\"; \
             filename*=UTF-8''a%22%3B%20filename%3Dx.html%0D%0Ab%20%C3%A9.pdf"
        );
    }
}
