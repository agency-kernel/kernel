//! How an email looks: the agency's logo (or its name) and colour above the text, its own line below. An agency that
//! published nothing gets the text alone. The page is plain tables and inline styles, the only ones mailboxes agree
//! on, and points at no outside address: nothing tells anybody that a message was opened.
use std::future::Future;
use std::pin::Pin;

use kernel_api::messaging::{TextFormat, render};
use kernel_api::{Json, RequestCtx};

use super::{Address, logo_id};

/// A picture every mailbox shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    /// `image/png` or `image/jpeg`.
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// What an agency chose; nothing by default.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Look {
    /// The agency's main colour, `#rrggbb`: a line above the text, never behind or on it.
    pub colour: Option<String>,
    pub logo: Option<Logo>,
    /// The agency chose a logo that not every mailbox shows: its name stands there instead.
    pub logo_left_out: bool,
    /// One line under every message.
    pub footer: Option<String>,
}

pub type LookFuture<'a> = Pin<Box<dyn Future<Output = Look> + Send + 'a>>;

/// Where an agency's look comes from. It never fails, and answers in a bounded time: a message leaves without a look
/// rather than late.
pub trait Looks: Send + Sync {
    fn look<'a>(&'a self, ctx: &'a RequestCtx) -> LookFuture<'a>;
}

/// `text` as HTML: every character shows as itself.
fn shown(text: &str) -> String {
    let mut one = Json::Object(Default::default());
    one["l"] = text.into();
    render("{l}", &one, TextFormat::Html)
}

/// A blank line starts a paragraph.
pub(super) fn paragraphs(text: &str) -> String {
    let texts = text.split("\n\n").filter(|p| !p.trim().is_empty());
    let one = |p: &str| {
        let lines: Vec<String> = p.trim().lines().map(shown).collect();
        format!("<p>{}</p>", lines.join("<br>"))
    };
    texts.map(one).collect()
}

/// `#rrggbb` and nothing else: it stands in a style.
fn is_colour(c: &str) -> bool {
    let hex = c.strip_prefix('#').unwrap_or_default();
    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Look {
    /// The HTML part: `text` in the look of the agency `name`.
    pub(crate) fn html(&self, text: &str, name: &str, from: &Address) -> String {
        let text = paragraphs(text);
        let body = if *self == Look::default() {
            text
        } else {
            let colour = self.colour.as_deref().filter(|c| is_colour(c));
            let line = colour.map(|c| format!("border-top:4px solid {c};"));
            let name = shown(name);
            let head = match &self.logo {
                Some(_) => format!(
                    "<img src=\"cid:{}\" alt=\"{name}\" height=\"48\" style=\"height:48px;width:auto;border:0\">",
                    shown(&logo_id(from)),
                ),
                None => format!("<strong>{name}</strong>"),
            };
            let foot = self.footer.as_deref().map(|f| {
                format!(
                    "<tr><td style=\"padding:16px 0;font-size:13px;color:#555555\">{}</td></tr>",
                    shown(f)
                )
            });
            format!(
                "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" \
                 style=\"max-width:600px;margin:0 auto;font-family:Arial,sans-serif\">\
                 <tr><td style=\"{}padding:16px 0\">{head}</td></tr><tr><td>{text}</td></tr>{}</table>",
                line.unwrap_or_default(),
                foot.unwrap_or_default(),
            )
        };
        format!("<!doctype html><html><body>{body}</body></html>")
    }

    /// The text part.
    pub(crate) fn plain(&self, text: String) -> String {
        match &self.footer {
            Some(f) => format!("{text}\n\n{f}"),
            None => text,
        }
    }
}
