//! Links in messages: the app's own address, and the page a step names at its record.
use kernel_api::ConfigKey;
use manifest::{AppLink, TemplateDecl, VarType};
use serde_json::Value as J;
use uuid::Uuid;

pub(crate) const APP_URL: ConfigKey = ConfigKey("messaging.app_url");

/// `messaging.app_url` when links can start with it: https, a host with an optional port and path, and nothing that
/// could send a reader elsewhere (user info, a query, a fragment, an escape). Anything else, the empty default
/// included, is none.
pub(crate) fn base(v: &str) -> Option<String> {
    let rest = v.strip_prefix("https://")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "./:-_".contains(c);
    (rest.starts_with(|c: char| c.is_ascii_alphanumeric()) && rest.chars().all(plain))
        .then(|| v.to_string())
}

/// Puts the address that opens `record` on the link's page in the template's link variable. It is made when the message
/// is sent and when the inbox shows it, never stored, so an old message follows the app's address. With no address (it
/// was removed since the send) the variable is empty: the inbox still opens the message's record by itself.
pub(crate) fn put(params: &mut J, t: &TemplateDecl, l: &AppLink, base: Option<&str>, record: Uuid) {
    let to = base.map(|b| format!("{b}#/{}?{}={record}", l.page, l.arg));
    for (var, _) in t.variables.iter().filter(|(_, v)| **v == VarType::Link) {
        params[var] = to.clone().unwrap_or_default().into();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_apps_own_https_address_carries_links() {
        for ok in [
            "https://app.example.test/app/",
            "https://localhost:8443/app/",
        ] {
            assert_eq!(super::base(ok).as_deref(), Some(ok));
        }
        for bad in [
            "",
            "http://app.example.test/",
            "https://",
            "https:///app/",
            "https://app.example.test@evil.example.test/",
            "https://app.example.test/?next=x",
            "https://app.example.test/#/x",
            "https://app.example.test/%2e",
            "javascript:alert(1)",
        ] {
            assert_eq!(super::base(bad), None, "{bad:?} would carry links");
        }
    }
}
