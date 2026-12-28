//! People sent to HubSpot's contacts (c-crm-hubspot, ADR 041). The gate of `adapter_crm` decides who may leave and with
//! which fields. Tested on a local fake server only: written from HubSpot's public documentation, never run against it.
//!
//! The agency makes a contact property with unique values in its account, named [`KEY_PROPERTY`]. It holds our key of a
//! person, and is the only way a contact is found: never by an email or a name, so a contact the agency
//! made itself is neither changed nor removed. HubSpot refuses a second contact with an email it already has: such a
//! person is refused, not merged. Without that property HubSpot refuses everyone.
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use adapter_crm::{Account, Failure, KIND, Reply, Service};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use kernel_api::{ConfigKey, Uuid};
use reqwest::header::HeaderValue;
use reqwest::{RequestBuilder, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

pub const ID: &str = "hubspot";
/// The access token of the agency's private app, with the right to read and write contacts, to read their
/// properties, and no other.
pub const TOKEN: ConfigKey = ConfigKey("crm.hubspot_token");
/// The internal name of the contact property that holds our key. Fixed: under another name nobody already there would
/// be found, and their removal would look done.
pub const KEY_PROPERTY: &str = "external_person_key";
/// A removed contact is erased for good. Otherwise it stays in HubSpot's recycle bin for a while, as one the agency
/// deletes by hand.
pub const ERASE: &str = "erase";
const HOST: &str = "api.hubapi.com";
const CONTACTS: &str = "/crm/v3/objects/contacts";
const PROPERTIES: &str = "/crm/v3/properties/contacts";
/// Until the connection is there. A round asks for many people: a CRM that is not there is known soon.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(10);

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    settings: &[SettingDecl {
        name: ERASE,
        ty: SettingType::Bool,
        required: false,
        routes_credential: false,
        retest: false,
    }],
    secrets: &[TOKEN.0],
    hosts: &[HOST],
    templates: None,
};

pub struct HubSpot {
    base: Url,
    http: reqwest::Client,
}

/// What is read of an answer about contacts.
#[derive(Deserialize)]
struct Written {
    #[serde(default)]
    results: Vec<Contact>,
    /// One for each contact refused, in an answer that is a success as a whole.
    #[serde(default)]
    errors: Vec<Refused>,
}

impl Contact {
    /// HubSpot's own id: a number, which may become a part of an address.
    fn id(&self) -> Option<&str> {
        let number = !self.id.is_empty() && self.id.bytes().all(|b| b.is_ascii_digit());
        number.then_some(self.id.as_str())
    }
}

#[derive(Deserialize)]
struct Refused {}

#[derive(Deserialize)]
struct Contact {
    id: String,
    #[serde(default)]
    properties: BTreeMap<String, Option<String>>,
}

/// All of them in one answer: this one has no pages.
#[derive(Deserialize)]
struct Properties {
    results: Vec<Property>,
}

#[derive(Deserialize)]
struct Property {
    name: String,
}

/// The kind of HubSpot's own refusal. Its words are not read: they may repeat a person's values.
#[derive(Deserialize)]
struct Said {
    category: String,
}

const NOT_FOUND: &str = "OBJECT_NOT_FOUND";

/// HubSpot itself says that what was asked for is not there: not a server in between, which answers 404 too.
fn is_gone(status: StatusCode, body: &[u8]) -> bool {
    let said = serde_json::from_slice::<Said>(body);
    status == StatusCode::NOT_FOUND && said.is_ok_and(|s| s.category == NOT_FOUND)
}

fn refusal(status: StatusCode, body: &[u8]) -> Failure {
    match status.as_u16() {
        401 | 403 => Failure::KeyRefused,
        // 423 and 477: the account is locked, or moves to another of their data centres.
        423 | 425 | 429 | 477 => Failure::Busy,
        // It waited for the rest of a request that had begun.
        408 => Failure::NoAnswer,
        // It does not say what for: cut, or not HubSpot's own words (a proxy). The person goes again.
        400..=499 if serde_json::from_slice::<Said>(body).is_err() => Failure::Busy,
        400..=499 => Failure::PersonRefused,
        // A server error, or a redirect: nobody knows how far the person got.
        _ => Failure::NoAnswer,
    }
}

impl HubSpot {
    pub fn new() -> Result<Self, String> {
        Self::with_base(&format!("https://{HOST}"))
    }

    /// A fake HubSpot on this machine, for tests. Any other address is refused: it would get the account's token.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Self::with_base(&format!("http://127.0.0.1:{port}"))
    }

    fn with_base(base: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| format!("CRM: HTTP client: {e}"))?;
        let base = Url::parse(base).map_err(|e| format!("CRM: address: {e}"))?;
        Ok(Self { base, http })
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        url.set_path(path);
        url
    }

    async fn call(
        &self,
        account: &Account<'_>,
        request: RequestBuilder,
    ) -> Result<(StatusCode, Vec<u8>), Failure> {
        let token = format!("Bearer {}", account.key.expose());
        let mut token = HeaderValue::try_from(token).map_err(|_| Failure::KeyRefused)?;
        token.set_sensitive(true);
        let answer = request.header("authorization", token).send().await;
        let answer = answer.map_err(|_| Failure::NoAnswer)?;
        let status = answer.status();
        let body = answer.bytes().await;
        // A refusal is a refusal, readable or not; a success that cannot be read is a lost answer.
        match body {
            Ok(b) => Ok((status, b.to_vec())),
            Err(_) if status.is_success() => Err(Failure::NoAnswer),
            Err(_) => Ok((status, vec![])),
        }
    }

    async fn put(
        &self,
        account: Account<'_>,
        person: Uuid,
        fields: &BTreeMap<String, Option<String>>,
    ) -> Result<(), Failure> {
        // HubSpot's names are in lower case. Of two that differ by case only, the one with a value counts: the other
        // is an old name to empty.
        let mut properties = BTreeMap::new();
        for (name, value) in fields {
            let held = properties.entry(name.to_lowercase()).or_insert("");
            if let Some(v) = value {
                *held = v;
            }
        }
        // A value under the name of our key would make this another person. A name to empty is an old choice of the
        // agency that was never sent.
        if properties
            .remove(KEY_PROPERTY)
            .is_some_and(|v| !v.is_empty())
        {
            return Err(Failure::PersonRefused);
        }
        let first = self.upsert(&account, person, &properties).await;
        if first != Err(Failure::PersonRefused) {
            return first;
        }
        // HubSpot refuses the whole person for one name it does not know. An old name the agency misspelt is emptied
        // for ever after: one that HubSpot does not have holds nothing to empty.
        if properties.values().all(|v| !v.is_empty()) {
            return first;
        }
        // One question for all names, so that many of them do not keep the round. No answer to it says nothing about
        // this person.
        let there = self.properties(&account).await?;
        let mut known = properties.clone();
        known.retain(|name, v| !v.is_empty() || there.contains(name));
        if known.len() == properties.len() {
            return first;
        }
        self.upsert(&account, person, &known).await
    }

    /// The names of the account's contact properties.
    async fn properties(&self, account: &Account<'_>) -> Result<BTreeSet<String>, Failure> {
        let request = self.http.get(self.url(PROPERTIES));
        let (status, body) = self.call(account, request).await?;
        if !status.is_success() {
            let why = refusal(status, &body);
            // The question names nobody.
            return Err(if why == Failure::PersonRefused {
                Failure::Busy
            } else {
                why
            });
        }
        let said: Properties = serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)?;
        Ok(said.results.into_iter().map(|p| p.name).collect())
    }

    async fn upsert(
        &self,
        account: &Account<'_>,
        person: Uuid,
        fields: &BTreeMap<String, &str>,
    ) -> Result<(), Failure> {
        let key = person.to_string();
        let mut properties = fields.clone();
        properties.insert(KEY_PROPERTY.into(), &key);
        let one = json!({ "idProperty": KEY_PROPERTY, "id": key, "properties": properties });
        let body = json!({ "inputs": [one] }).to_string();
        let request = self
            .http
            .post(self.url(&format!("{CONTACTS}/batch/upsert")));
        let request = request.header("content-type", "application/json");
        let (status, body) = self.call(account, request.body(body)).await?;
        if !status.is_success() {
            return Err(refusal(status, &body));
        }
        let said: Written = serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)?;
        match said.results.as_slice() {
            _ if !said.errors.is_empty() => Err(Failure::PersonRefused),
            [one] if one.id().is_some() => Ok(()),
            _ => Err(Failure::NoAnswer),
        }
    }

    /// HubSpot's own id of the person's contact, if it has one.
    async fn find(&self, account: &Account<'_>, person: Uuid) -> Result<Option<String>, Failure> {
        let key = person.to_string();
        let mut url = self.url(&format!("{CONTACTS}/{key}"));
        url.query_pairs_mut()
            .append_pair("idProperty", KEY_PROPERTY)
            .append_pair("properties", KEY_PROPERTY);
        let (status, body) = self.call(account, self.http.get(url)).await?;
        if is_gone(status, &body) {
            return Ok(None);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Failure::NoAnswer);
        }
        if !status.is_success() {
            return Err(refusal(status, &body));
        }
        let found: Contact = serde_json::from_slice(&body).map_err(|_| Failure::NoAnswer)?;
        // What is removed next is this contact: it must hold our key, and its id becomes a part of the address.
        let ours = found.properties.get(KEY_PROPERTY) == Some(&Some(key));
        match found.id() {
            Some(id) if ours => Ok(Some(id.to_string())),
            _ => Err(Failure::NoAnswer),
        }
    }

    async fn remove(&self, account: Account<'_>, person: Uuid) -> Result<(), Failure> {
        let Some(id) = self.find(&account, person).await? else {
            return Ok(());
        };
        let erase = account.settings.get(ERASE) == Some(&SettingValue::Bool(true));
        let request = if erase {
            let request = self.http.post(self.url(&format!("{CONTACTS}/gdpr-delete")));
            let request = request.header("content-type", "application/json");
            request.body(json!({ "objectId": id }).to_string())
        } else {
            self.http.delete(self.url(&format!("{CONTACTS}/{id}")))
        };
        let (status, body) = self.call(&account, request).await?;
        // Nothing to say is HubSpot's answer to a removal. Another success is a page of a server in between: the
        // person stays to be removed. Someone else removed it since it was found: the next round is done.
        if status == StatusCode::NO_CONTENT {
            Ok(())
        } else {
            Err(refusal(status, &body))
        }
    }
}

impl Service for HubSpot {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn put<'a>(
        &'a self,
        account: Account<'a>,
        person: Uuid,
        fields: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a> {
        Box::pin(self.put(account, person, fields))
    }

    fn remove<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a> {
        Box::pin(self.remove(account, person))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR 037 decision 5: only the declared host, over HTTPS.
    #[test]
    fn the_token_goes_to_hubspot() {
        let at = HubSpot::new().unwrap().base;
        assert_eq!(
            at.as_str(),
            "https://api.hubapi.com/",
            "A TOKEN GOES SOMEWHERE ELSE"
        );
        assert_eq!(DECLARATION.hosts, ["api.hubapi.com"]);
    }
}
