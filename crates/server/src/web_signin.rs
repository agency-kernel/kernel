//! The web app's browser sign-in settings (f-browser-signin, ADR 006): the identity provider's authorize and token
//! endpoints, the app's public client id, the scope that gives the tenant audience, and the app's own address (the
//! redirect address registered at the provider). The app reads them from `/app/signin.json` at launch and signs in
//! with the code flow and PKCE (spikes/s4-ui/web/src/signin.ts). None of them is a secret: a public client has none.
//!
//! The server always answers `/app/signin.json` (never the build's own file):
//! - all five variables set and valid: the settings, and the app's page allows `connect-src` to the identity
//!   provider's origin (the origin of `AP_OIDC_ISSUER`) and nowhere else: the token endpoint must be on it;
//! - none set: `{}`, no sign-in;
//! - some set, or one invalid: said once on stderr, naming the variable and never its value, and no sign-in.
//!
//! `token_links: true` (the app takes a sign-in link's `#token=`, GA22) is in the answer of `testkit` builds only: the
//! demo and the tests, whose dev tokens are testkit-only too.

use std::sync::LazyLock;

use axum::body::Bytes;

const VARS: [&str; 6] = [
    "AP_OIDC_CLIENT_ID",
    "AP_OIDC_AUTHORIZE_URL",
    "AP_OIDC_TOKEN_URL",
    "AP_OIDC_SCOPE",
    "AP_APP_URL",
    "AP_OIDC_ISSUER",
];

/// What the server answers for the web app's browser sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSignIn {
    /// The `/app/signin.json` document.
    pub doc: Bytes,
    /// The identity provider's origin the app's page may call (`connect-src`), when the sign-in is on.
    pub connect: Option<String>,
}

impl WebSignIn {
    /// No sign-in: `{}`, or `{"token_links":true}` when links are allowed.
    pub fn off(links: bool) -> Self {
        let doc = if links {
            serde_json::json!({ "token_links": true })
        } else {
            serde_json::json!({})
        };
        Self {
            doc: Bytes::from(doc.to_string()),
            connect: None,
        }
    }
}

/// The usager app's `/app/native/signin.json` (f-phone-app-signin): the web app's settings when the web app is served,
/// since the provider sends the person back to it and it hands them on to the usager app
/// (spikes/s4-ui/web/src/signin.ts), else no sign-in; sign-in links as for the web app. Its pages call no provider: no
/// `connect`, the usager app's CSP stays closed.
pub fn for_native(web: &WebSignIn, web_app: bool, links: bool) -> WebSignIn {
    if web_app {
        WebSignIn {
            doc: web.doc.clone(),
            connect: None,
        }
    } else {
        WebSignIn::off(links)
    }
}

/// The settings from the values of `VARS` in order (`None`: unset or empty); `links`: a testkit build.
pub fn settings(v: [Option<String>; 6], links: bool) -> Result<WebSignIn, String> {
    // the issuer is the API's own setting (oidc.rs) and is set without a browser sign-in: it does not count here
    if v[..5].iter().all(Option::is_none) {
        return Ok(WebSignIn::off(links));
    }
    if let Some(i) = v.iter().position(Option::is_none) {
        return Err(format!(
            "{} is not set (the browser sign-in needs all of {})",
            VARS[i],
            VARS.join(", ")
        ));
    }
    let [client_id, authorize, token, scope, app, issuer] = v.map(Option::unwrap_or_default);
    let short = |s: &str, max: usize, var: &str| {
        if s.len() > max || s.chars().any(char::is_control) {
            Err(format!("{var} is too long or holds a control character"))
        } else {
            Ok(())
        }
    };
    short(&client_id, 200, VARS[0])?;
    short(&scope, 500, VARS[3])?;
    endpoint(&authorize, VARS[1])?;
    let token_url = endpoint(&token, VARS[2])?;
    let app_url = endpoint(&app, VARS[4])?;
    let idp = endpoint(&issuer, VARS[5])?.origin().ascii_serialization();
    if token_url.origin().ascii_serialization() != idp {
        return Err(format!("{} must be on the origin of {}", VARS[2], VARS[5]));
    }
    if app_url.path() != "/app/" || app_url.query().is_some() {
        return Err(format!(
            "{} must be the web app's own address, ending in /app/",
            VARS[4]
        ));
    }
    let mut doc = serde_json::json!({
        "authorization_endpoint": authorize,
        "token_endpoint": token,
        "client_id": client_id,
        "scope": scope,
        "redirect_uri": app,
    });
    if links {
        doc["token_links"] = serde_json::Value::Bool(true);
    }
    Ok(WebSignIn {
        doc: Bytes::from(doc.to_string()),
        connect: Some(idp),
    })
}

/// An address the browser is sent to or calls: https, or http to a loopback address (local runs); no user info and
/// no fragment, at most 500 bytes.
fn endpoint(v: &str, var: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(v).map_err(|_| format!("{var} is not a URL"))?;
    // the parser drops tab and newline silently: refuse them, so the published text is the one checked
    if v.len() > 500
        || v.chars().any(char::is_control)
        || v != v.trim()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(format!(
            "{var} must have no user info, fragment, control character or surrounding space, at most 500 bytes"
        ));
    }
    let host = url.host_str().unwrap_or("");
    let host = host.strip_suffix('.').unwrap_or(host);
    let loopback = host == "localhost"
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|a| a.is_loopback());
    match url.scheme() {
        "https" => Ok(url),
        "http" if loopback => Ok(url),
        _ => Err(format!(
            "{var} must be https (http only to a loopback address)"
        )),
    }
}

/// The settings from the environment, read once.
pub static WEB: LazyLock<WebSignIn> = LazyLock::new(|| {
    let links = cfg!(feature = "testkit");
    // Literal names: `crates/fitness/tests/env.rs` checks each read against `config/env.yaml`.
    let read = |v: Result<String, std::env::VarError>| v.ok().filter(|s| !s.is_empty());
    let values = [
        read(std::env::var("AP_OIDC_CLIENT_ID")),
        read(std::env::var("AP_OIDC_AUTHORIZE_URL")),
        read(std::env::var("AP_OIDC_TOKEN_URL")),
        read(std::env::var("AP_OIDC_SCOPE")),
        read(std::env::var("AP_APP_URL")),
        read(std::env::var("AP_OIDC_ISSUER")),
    ];
    settings(values, links).unwrap_or_else(|why| {
        eprintln!("browser sign-in is off: {why}");
        WebSignIn::off(links)
    })
});

#[cfg(test)]
mod tests {
    use super::*;

    const IDP: &str = "https://id.example.test";

    fn good() -> [Option<String>; 6] {
        [
            "web-app",
            "https://id.example.test/oauth/v2/authorize",
            "https://id.example.test/oauth/v2/token",
            "openid urn:example:aud",
            "https://app.example.test/app/",
            "https://id.example.test",
        ]
        .map(|s| Some(s.to_string()))
    }

    fn with(i: usize, v: &str) -> [Option<String>; 6] {
        let mut g = good();
        g[i] = Some(v.to_string());
        g
    }

    fn doc(w: &WebSignIn) -> serde_json::Value {
        serde_json::from_slice(&w.doc).unwrap()
    }

    #[test]
    fn all_set_gives_the_settings_and_the_providers_origin_none_set_gives_none() {
        let w = settings(good(), false).unwrap();
        let d = doc(&w);
        assert_eq!(d["client_id"], "web-app");
        assert_eq!(d["redirect_uri"], "https://app.example.test/app/");
        assert_eq!(
            d["token_endpoint"],
            "https://id.example.test/oauth/v2/token"
        );
        assert_eq!(d.as_object().unwrap().len(), 5);
        assert_eq!(w.connect.as_deref(), Some(IDP));
        let mut none: [Option<String>; 6] = Default::default();
        assert_eq!(settings(none.clone(), false), Ok(WebSignIn::off(false)));
        none[5] = Some(IDP.into());
        assert_eq!(
            settings(none, false),
            Ok(WebSignIn::off(false)),
            "the issuer alone is the API's, no sign-in"
        );
        assert_eq!(doc(&WebSignIn::off(false)), serde_json::json!({}));
    }

    #[test]
    fn sign_in_links_only_in_testkit_builds() {
        assert_eq!(
            doc(&settings(good(), false).unwrap()).get("token_links"),
            None,
            "a product build takes no sign-in link"
        );
        assert_eq!(doc(&settings(good(), true).unwrap())["token_links"], true);
        assert_eq!(
            doc(&WebSignIn::off(true)),
            serde_json::json!({ "token_links": true })
        );
        assert_eq!(
            doc(&WebSignIn::off(false)).get("token_links"),
            None,
            "a product build without sign-in takes none either"
        );
    }

    #[test]
    fn the_usager_app_signs_in_through_the_web_app_or_not_at_all() {
        let web = settings(good(), false).unwrap();
        let n = for_native(&web, true, false);
        assert_eq!(
            n.doc, web.doc,
            "the web app's settings: its address is the redirect"
        );
        assert_eq!(n.connect, None, "the usager app's pages call no provider");
        assert_eq!(
            for_native(&web, false, false),
            WebSignIn::off(false),
            "no web app to come back to: no sign-in for the usager app"
        );
        assert_eq!(for_native(&web, false, true), WebSignIn::off(true));
    }

    #[test]
    fn some_set_is_refused_naming_the_missing_variable() {
        let mut g = good();
        g[2] = None;
        let e = settings(g, false).unwrap_err();
        assert!(e.starts_with("AP_OIDC_TOKEN_URL is not set"), "{e}");
    }

    #[test]
    fn an_endpoint_must_be_https_without_user_info() {
        for (i, bad) in [
            (1, "http://id.example.test/authorize"),
            (2, "https://good.example.test@evil.example.test/token"),
            (1, "javascript:alert(1)"),
            (2, "https://id.example.test/token#x"),
            (4, "http://192.168.1.4/app/"),
            (5, "http://id.example.test"),
        ] {
            let e = settings(with(i, bad), false).err();
            assert!(
                e.is_some(),
                "an insecure sign-in endpoint is refused: {bad}"
            );
            let e = e.unwrap_or_default();
            assert!(e.starts_with(VARS[i]) && !e.contains(bad), "{bad}: {e}");
        }
        // the URL parser drops tab and newline, so the checked URL would differ from the published text
        for (i, bad) in [
            (1, "https://id.example.test/oauth/v2/auth\norize"),
            (4, "https://app.example.test/app/\t"),
        ] {
            assert!(
                settings(with(i, bad), false).is_err(),
                "an endpoint holding a control character is refused: {bad:?}"
            );
        }
        // the URL parser strips them too (rev4 #53): the published text must be the one checked
        for (i, bad) in [
            (1, " https://id.example.test/authorize"),
            (4, "https://app.example.test/app/ "),
        ] {
            assert!(
                settings(with(i, bad), false).is_err(),
                "an endpoint with space around it is refused: {bad:?}"
            );
        }
        let local = |i: usize, v: &str| {
            let mut g = with(i, v);
            g[2] = Some("http://localhost:8080/token".into());
            g[5] = Some("http://localhost:8080".into());
            settings(g, false)
        };
        assert!(local(1, "http://localhost:8080/authorize").is_ok());
        assert!(local(1, "http://127.0.0.1:8080/authorize").is_ok());
    }

    #[test]
    fn the_token_endpoint_is_on_the_providers_origin() {
        for bad in [
            "https://other.example.test/token",
            "https://id.example.test:8443/token",
        ] {
            let e = settings(with(2, bad), false).err();
            assert!(
                e.is_some(),
                "a token endpoint off the provider's origin is refused: {bad}"
            );
            assert!(e.unwrap_or_default().contains("origin of AP_OIDC_ISSUER"));
        }
        let mut g = with(5, "https://id.example.test/");
        g[2] = Some("https://id.example.test/oauth/v2/token".into());
        assert_eq!(
            settings(g, false).unwrap().connect.as_deref(),
            Some(IDP),
            "the origin only, no path"
        );
    }

    #[test]
    fn the_app_address_is_the_app_itself() {
        for bad in [
            "https://app.example.test/",
            "https://app.example.test/app/x",
            "https://app.example.test/app/?a=1",
        ] {
            let e = settings(with(4, bad), false).err();
            assert!(
                e.is_some(),
                "only the app's own address is a redirect: {bad}"
            );
            assert!(e.unwrap_or_default().contains("ending in /app/"), "{bad}");
        }
    }

    #[test]
    fn a_control_character_or_an_oversized_value_is_refused() {
        assert!(
            settings(with(0, "web\napp"), false)
                .unwrap_err()
                .starts_with("AP_OIDC_CLIENT_ID")
        );
        assert!(
            settings(with(3, &"s".repeat(501)), false)
                .unwrap_err()
                .starts_with("AP_OIDC_SCOPE")
        );
    }
}
