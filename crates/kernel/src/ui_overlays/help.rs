//! `GET /v1/help` (bo-help-content, ADR 030 decision 12): where a signed-in person gets help. The published link and
//! phone (`help.link`, `help.phone`: declared config keys, so the console edits them with the other settings and a
//! draft never shows), and the help texts of the caller's own audiences in their language: the pack's labels
//! `help.text.<audience>`, reworded by the tenant's live overlay like any text. Never another audience's text.
//!
//! Who may read it is Cedar's: `view` on the kernel entity `Help` (attribute the tenant), so a pack says who has
//! help, and a system cause has none. Nothing here widens a view: it reads no record.
use std::collections::BTreeMap;

use kernel_api::targets::Targets;
use kernel_api::{ConfigKey, PortError, PortResult, RequestCtx, Settings};
use manifest::Manifest;
use manifest::targets::Dimension;

use super::{Surface, Texts};
use crate::{Kernel, KernelError};

/// The page people open from Help.
pub const LINK: ConfigKey = ConfigKey("help.link");
/// The number people call from Help.
pub const PHONE: ConfigKey = ConfigKey("help.phone");
/// The pack's label of an audience's help text: this prefix, then the audience (a role the pack's targets declare).
pub const TEXT_PREFIX: &str = "help.text.";

/// What `GET /v1/help` answers: empty texts are not set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Help {
    pub link: String,
    pub phone: String,
    /// Audience to text, for the caller's own audiences that have one, in the asked language.
    pub texts: BTreeMap<String, String>,
}

/// The audiences whose help text a caller with `roles` reads: the pack's declared audience values the caller holds,
/// each with a `help.text.<audience>` label.
pub fn audiences_of<'a>(m: &'a Manifest, roles: &[String]) -> Vec<&'a str> {
    m.targets
        .values
        .get(&Dimension::Audience)
        .into_iter()
        .flatten()
        .filter(|a| roles.contains(a))
        .filter(|a| m.labels.contains_key(&format!("{TEXT_PREFIX}{a}")))
        .map(String::as_str)
        .collect()
}

impl Kernel {
    /// The help a signed-in caller reads (module doc): Cedar `view` on `Help` first, nothing told otherwise. `mode`:
    /// the app's mode they are in, for an agency whose groups give one its own page or number (PERM-0349); one the
    /// pack does not declare counts as none.
    pub async fn help(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        locale: Option<&str>,
        mode: Option<&str>,
    ) -> PortResult<Help> {
        // A user acting under another cause has no principal (`Kernel::principal`); system principals are the pack's.
        let s = self.open(ctx, false).await?;
        let r = async {
            let now = self.clock.now(ctx.tenant).timestamp();
            if !s
                .engine
                .help_allowed(ctx.tenant, ctx.actor, &s.principal, "view", now)
            {
                return Err(KernelError::Forbidden);
            }
            let live: Texts = self.overlay_row(&s, ctx, false).await?.1.live.texts();
            let texts = audiences_of(m, &s.principal.roles)
                .into_iter()
                .filter_map(|a| {
                    let t = live.text(m, &format!("{TEXT_PREFIX}{a}"), locale, Surface::App)?;
                    Some((a.to_string(), t))
                })
                .collect();
            Ok(texts)
        }
        .await;
        let texts = self.finish(s, r).await?;
        let mut at = Targets::default();
        match mode.filter(|v| m.targets.allows(Dimension::Mode, v)) {
            Some(v) => at.mode = Some(v.to_string()),
            None => drop(at.absent.insert(Dimension::Mode)),
        }
        Ok(Help {
            link: self.help_setting(ctx, LINK, &at).await?,
            phone: self.help_setting(ctx, PHONE, &at).await?,
            texts,
        })
    }

    async fn help_setting(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        at: &Targets,
    ) -> PortResult<String> {
        let v = self.setting_for(ctx, key, at).await?;
        let text = v.as_str().map(String::from);
        text.ok_or_else(|| PortError::Internal(format!("config {}: not text", key.0)))
    }

    /// Whether the caller may ask the help chat (f-ai-help-chat): whoever reads the agency's help, by the same Cedar
    /// `view` on `Help`; a system cause may not. It reads no record, so nothing it allows names a person.
    pub async fn may_ask_help(&self, ctx: &RequestCtx) -> PortResult<()> {
        let s = self.open(ctx, false).await?;
        let now = self.clock.now(ctx.tenant).timestamp();
        let r = if s
            .engine
            .help_allowed(ctx.tenant, ctx.actor, &s.principal, "view", now)
        {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        };
        Ok(self.finish(s, r).await?)
    }
}
