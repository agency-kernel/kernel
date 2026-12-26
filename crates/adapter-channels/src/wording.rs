//! What a message says: the pack's text for the template and variant the dispatcher chose. The kernel already wrote the
//! times (the agency's, and the reader's own where it differs); the dates are written here.
use std::collections::BTreeMap;
use std::fmt::Write;

use chrono::NaiveDate;
use kernel_api::Json;
use kernel_api::messaging::Message;

/// A template's text in the reader's language, as the pack wrote it.
pub struct Template {
    pub text: String,
    /// For a channel with subjects. `{sender}` is the name the message is from.
    pub subject: String,
    /// How each date variable is written, a `strftime` pattern.
    pub dates: BTreeMap<String, String>,
}

pub trait Texts: Send + Sync {
    /// The template of this message, for its variant and language; `None` when the pack has none.
    fn template(&self, message: &Message) -> Option<Template>;
}

impl Template {
    /// The message's values as its reader sees them. One that is no date stays as it is.
    pub(crate) fn values(&self, params: &Json) -> Json {
        let mut out = params.clone();
        for (name, pattern) in &self.dates {
            let date = params.get(name).and_then(Json::as_str);
            let Some(d) = date.and_then(|d| d.parse::<NaiveDate>().ok()) else {
                continue;
            };
            let mut text = String::new();
            if write!(text, "{}", d.format(pattern)).is_ok() {
                out[name] = text.into();
            }
        }
        out
    }
}
