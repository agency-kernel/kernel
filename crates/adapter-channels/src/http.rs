//! One HTTPS request to a provider, the same for every adapter that speaks HTTP, and what a request that got no usable
//! answer means. The rule under all of it: a message is sent again only when it certainly did not leave.
//!
//! Tested on local fake servers (`tests` below), so an adapter's own tests hold its request and its answers only.
use std::time::Duration;

use reqwest::header::HeaderMap;
pub use reqwest::{Client, RequestBuilder, StatusCode, Url};

use crate::provider::Failure;

/// How long a request may take.
#[derive(Clone, Copy)]
struct Limits {
    /// Until the connection is there: past it, nothing left. Shorter than `whole`, which cannot tell.
    connect: Duration,
    /// For the whole exchange. Shorter than half a delivery's lease (docs/messaging.md).
    whole: Duration,
}
const LIMITS: Limits = Limits {
    connect: Duration::from_secs(5),
    whole: Duration::from_secs(10),
};
/// The most of an answer that is read, in bytes.
const ANSWER_MAX: usize = 64 * 1024;

/// An answer. Its words stay in the adapter: they may repeat a key, an address or the text.
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// Empty when it was cut, or longer than is read.
    pub body: Vec<u8>,
}

/// A client with both time limits. It follows no redirect: the key and the message stay with the provider's own host.
pub fn client() -> Result<Client, String> {
    limited(LIMITS)
}

fn limited(limits: Limits) -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(limits.connect)
        .timeout(limits.whole)
        .build()
        .map_err(|e| format!("HTTP client: {e}"))
}

/// Sends the request once.
pub async fn send(request: RequestBuilder) -> Result<Answer, Failure> {
    let mut r = match request.send().await {
        Ok(r) => r,
        Err(e) if e.is_connect() => return Err(Failure::NotReached),
        // A key with a line break, for one: the request was never made.
        Err(e) if e.is_builder() => return Err(Failure::KeyRefused),
        Err(_) => return Err(Failure::NoAnswer),
    };
    let (status, headers) = (r.status(), r.headers().clone());
    let mut body = Vec::new();
    loop {
        match r.chunk().await {
            Ok(Some(part)) if body.len() + part.len() <= ANSWER_MAX => body.extend(part),
            Ok(None) => break,
            _ => {
                body.clear();
                break;
            }
        }
    }
    Ok(Answer {
        status,
        headers,
        body,
    })
}

/// What a status that is no success means whatever the provider says with it; `None` for a refusal the adapter reads.
pub fn unread(status: StatusCode) -> Option<Failure> {
    match status {
        StatusCode::TOO_MANY_REQUESTS | StatusCode::TOO_EARLY => Some(Failure::Busy),
        // It waited for the rest of a request that had begun.
        StatusCode::REQUEST_TIMEOUT => Some(Failure::NoAnswer),
        s if s.is_client_error() => None,
        // A server error, or a redirect: nobody knows how far the message got.
        _ => Some(Failure::NoAnswer),
    }
}

#[cfg(test)]
mod tests;
