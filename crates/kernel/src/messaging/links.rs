//! Links in messages: the app's own address, and the page a step names at its record.
use kernel_api::{ConfigKey, Record, TenantId, Value};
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
///
/// `rec` is the record as it is now, for the fields the link shows.
pub(crate) fn put(
    params: &mut J,
    t: &TemplateDecl,
    l: &AppLink,
    base: Option<&str>,
    (tenant, record): (TenantId, Uuid),
    rec: Option<&Record>,
) {
    let mut args = format!("{}={record}", l.arg);
    if let Some(a) = &l.agency {
        args += &format!("&{a}={}", tenant.0);
    }
    for (arg, field) in &l.fields {
        if let Some(Value::Int(v)) = rec.and_then(|r| r.get(field)) {
            args += &format!("&{arg}={v}");
        }
    }
    let to = base.map(|b| format!("{b}#/{}?{args}", l.page));
    for (var, _) in t.variables.iter().filter(|(_, v)| **v == VarType::Link) {
        params[var] = to.clone().unwrap_or_default().into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arguments beside the record: the agency, and the record's fields as they are at the send.
    #[test]
    fn a_link_names_the_agency_and_shows_the_records_fields() {
        let t: TemplateDecl = serde_json::from_value(serde_json::json!({
            "key": "t", "variables": { "open": "link" }, "variants": []
        }))
        .unwrap();
        let l: AppLink = serde_json::from_value(serde_json::json!({
            "page": "p", "agency": "a", "fields": { "n": "round" }
        }))
        .unwrap();
        let (tenant, id) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let rec = Record::from([("round".to_string(), Value::Int(3))]);
        let mut params = serde_json::json!({});
        let of = (TenantId(tenant), id);
        put(&mut params, &t, &l, Some("https://x.test/"), of, Some(&rec));
        assert_eq!(
            params["open"],
            format!("https://x.test/#/p?id={id}&a={tenant}&n=3"),
            "the invited person's link"
        );
    }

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
