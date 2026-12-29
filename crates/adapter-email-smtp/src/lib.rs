//! Email over the SMTP server an agency names (c-email-smtp part 2). The gate of `adapter_channels::email` decides
//! whether a message may leave. Tested on a local fake server only, never against a real one.
//!
//! **The server is the tenant's input.** Its name is resolved here, each address is checked by the rule the setting was
//! checked by ([`host::refused`], ADR 037 decision 5), and the connection goes to exactly those addresses: the name is not looked up again, so it
//! cannot change its answer in between. Only the ports of mail are used.
//!
//! **Always TLS**, with a certificate for the server's name: at once on port 465, else by STARTTLS. A server without
//! it gets no password and no message.
//!
//! SMTP cannot be asked for a message, and drops no repeat. A lost answer stays unknown ([`Failure::CannotTell`]). The
//! `Message-ID` is the same for every try of one message, so a mailbox may still show a repeat once.
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use adapter_channels::email::{
    Address, Email, Failure, KIND, Line, Reply, SENDER, Service, logo_id,
};
use kernel_api::ConfigKey;
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue, host};
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::Error;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{AsyncSmtpConnection, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::ClientId;
use sha2::{Digest, Sha256};
use tokio::time::timeout;

#[cfg(test)]
mod tests;

pub const ID: &str = "smtp";
pub const PASSWORD: ConfigKey = ConfigKey("email.smtp_password");
pub const HOST: &str = "host";
pub const PORT: &str = "port";
pub const USER: &str = "username";
/// TLS from the first byte.
const TLS_PORT: u16 = 465;
/// The ports of mail: any other would let a tenant look at what else a server runs.
const PORTS: [u16; 4] = [TLS_PORT, 587, 2525, 25];
/// For everything before the message, and again for the message.
const LIMIT: Duration = Duration::from_secs(20);
/// Servers that got the message are not waited for.
const GOODBYE: Duration = Duration::from_secs(1);

const fn setting(name: &'static str, ty: SettingType) -> SettingDecl {
    SettingDecl {
        name,
        ty,
        required: true,
        // Another server or user needs its own password.
        routes_credential: true,
        retest: true,
    }
}

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    settings: &[
        setting(HOST, SettingType::Host),
        setting(PORT, SettingType::Int),
        setting(USER, SettingType::Text),
        SENDER[0],
        SENDER[1],
    ],
    secrets: &[PASSWORD.0],
    // Whichever the agency names.
    hosts: &[],
    templates: None,
};

pub struct Smtp {
    /// For everything before the message.
    before: Duration,
    /// For the message and its answer.
    message: Duration,
    #[cfg(test)]
    net: tests::Net,
}

#[cfg(not(test))]
impl Default for Smtp {
    fn default() -> Self {
        Self {
            before: LIMIT,
            message: LIMIT,
        }
    }
}

/// How a step before the message failed: `permanent` when the server says no for good. Nothing left yet.
fn before(e: Error, permanent: Failure) -> Failure {
    if e.is_permanent() {
        permanent
    } else if e.is_transient() {
        Failure::Busy
    } else {
        Failure::NotReached
    }
}

async fn in_time<T>(
    limit: Duration,
    late: Failure,
    work: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    timeout(limit, work).await.unwrap_or(Err(late))
}

impl Smtp {
    /// The addresses of the agency's server. One that is private makes the whole name private.
    async fn addresses(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Failure> {
        if host::refused(host) {
            return Err(Failure::NotReached);
        }
        let found = self.resolve(host, port).await?;
        if found.iter().any(|a| host::refused(&a.ip().to_string())) {
            return Err(Failure::NotReached);
        }
        Ok(found)
    }

    #[cfg(not(test))]
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, Failure> {
        let found = tokio::net::lookup_host((host, port)).await;
        Ok(found.map_err(|_| Failure::NotReached)?.collect())
    }

    fn tls(&self, host: &str) -> Result<TlsParameters, Failure> {
        let tls = TlsParameters::builder(host.to_string());
        #[cfg(test)]
        let tls = tls.add_root_certificate(self.net.trusted.clone());
        tls.build_rustls().map_err(|_| Failure::NotReached)
    }

    /// Signed in to the agency's server, over TLS.
    async fn signed_in(
        &self,
        line: &Line<'_>,
        me: &ClientId,
    ) -> Result<AsyncSmtpConnection, Failure> {
        let host = line.text(HOST);
        let port = match line.settings.get(PORT) {
            Some(SettingValue::Int(p)) => u16::try_from(*p).unwrap_or(0),
            _ => 0,
        };
        if !PORTS.contains(&port) {
            return Err(Failure::NotReached);
        }
        let found = self.addresses(host, port).await?;
        #[cfg(test)]
        let found = self.net.route(found);
        let at_once = (port == TLS_PORT).then(|| self.tls(host)).transpose()?;
        let own = found.as_slice();
        let reached =
            AsyncSmtpConnection::connect_tokio1(own, Some(self.before), me, at_once, None);
        let mut c = reached.await.map_err(|e| before(e, Failure::Busy))?;
        if !c.is_encrypted() {
            let tls = self.tls(host)?;
            let up = c.starttls(tls, me).await;
            up.map_err(|_| Failure::NotReached)?;
        }
        let who = Credentials::new(line.text(USER).into(), line.key.expose().into());
        let known = c.auth(&[Mechanism::Plain, Mechanism::Login], &who).await;
        known.map_err(|e| match e.is_client() {
            // It has no way to sign in that carries a password.
            true => Failure::KeyRefused,
            false => before(e, Failure::KeyRefused),
        })?;
        Ok(c)
    }

    async fn post(&self, line: Line<'_>, mail: &Email) -> Result<String, Failure> {
        let id = message_id(mail);
        let (from, to) = (mailbox(None, &mail.from)?, mailbox(None, &mail.to)?);
        let answers = mail.reply_to.as_ref().and_then(|a| mailbox(None, a).ok());
        let message = lettre::Message::builder()
            .message_id(Some(id.clone()))
            .from(mailbox(Some(&mail.from_name), &mail.from)?)
            .to(to.clone())
            .subject(mail.subject.as_str());
        let message = match answers {
            Some(a) => message.reply_to(a),
            None => message,
        };
        let message = message.multipart(parts(mail)?);
        let message = message.map_err(|_| Failure::MessageRefused)?.formatted();
        let me = ClientId::Domain(from.email.domain().to_string());
        let mut c = in_time(self.before, Failure::NotReached, async {
            let mut c = self.signed_in(&line, &me).await?;
            let sender = c.command(Mail::new(Some(from.email), vec![])).await;
            sender.map_err(|e| before(e, Failure::SenderRefused))?;
            let reader = c.command(Rcpt::new(to.email, vec![])).await;
            reader.map_err(|e| before(e, Failure::AddressRefused))?;
            let open = c.command(Data).await;
            open.map_err(|e| before(e, Failure::MessageRefused))?;
            Ok(c)
        })
        .await?;
        // From here on the server may have the message, whatever happens to its answer.
        in_time(self.message, Failure::NoAnswer, async {
            let taken = c.message(&message).await;
            taken.map_err(|e| match before(e, Failure::MessageRefused) {
                Failure::NotReached => Failure::NoAnswer,
                f => f,
            })
        })
        .await?;
        let _ = timeout(GOODBYE, c.quit()).await;
        Ok(id)
    }
}

/// The text, and the HTML with the logo it shows.
fn parts(mail: &Email) -> Result<MultiPart, Failure> {
    let (text, html) = (mail.text.clone(), mail.html.clone());
    let Some(logo) = &mail.logo else {
        return Ok(MultiPart::alternative_plain_html(text, html));
    };
    let mime = logo.mime.parse().map_err(|_| Failure::MessageRefused)?;
    let picture = Attachment::new_inline(logo_id(&mail.from)).body(logo.bytes.clone(), mime);
    let shown = MultiPart::related()
        .singlepart(SinglePart::html(html))
        .singlepart(picture);
    Ok(MultiPart::alternative()
        .singlepart(SinglePart::plain(text))
        .multipart(shown))
}

fn mailbox(name: Option<&str>, a: &Address) -> Result<Mailbox, Failure> {
    let email = a.expose().parse().map_err(|_| Failure::MessageRefused)?;
    Ok(Mailbox::new(name.map(String::from), email))
}

/// The same for every try of one message, and nothing of ours can be read from it.
fn message_id(mail: &Email) -> String {
    let hash = Sha256::digest(mail.key.as_bytes());
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let host = mail.from.expose().split_once('@').map_or("", |(_, h)| h);
    format!("<{hex}@{host}>")
}

impl Service<Email> for Smtp {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, mail: &'a Email) -> Reply<'a, String> {
        Box::pin(self.post(line, mail))
    }

    fn find<'a>(&'a self, _: Line<'a>, _: &'a str) -> Reply<'a, Option<String>> {
        Box::pin(async { Err(Failure::CannotTell) })
    }
}
