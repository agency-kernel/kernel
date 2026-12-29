//! The look of an agency's emails, from what it published for the app: its main colour (`brand.palette`), its light logo
//! (`brand.pictures`) and its own line (`brand.message_footer`). What cannot be read, or shown by every mailbox, is left
//! out, and after `messaging.look_wait_ms` the whole look: the message leaves all the same.
use std::sync::Arc;
use std::time::Duration;

use adapter_channels::email::{Logo, Look, LookFuture, Looks};
use kernel::Kernel;
use kernel_api::{ConfigKey, RequestCtx, Settings};
use manifest::theme::Palette;
use manifest::{FileKind, Manifest};

const PALETTE: ConfigKey = ConfigKey("brand.palette");
const WAIT_MS: ConfigKey = ConfigKey("messaging.look_wait_ms");
const FOOTER: ConfigKey = ConfigKey("brand.message_footer");
/// The colour of the line above the text.
const MAIN: &str = "color.brand.primary";

pub struct AgencyLooks {
    pub kernel: Arc<Kernel>,
    pub manifest: &'static Manifest,
}

impl AgencyLooks {
    async fn colour(&self, ctx: &RequestCtx) -> Option<String> {
        let own = Palette::of(&self.kernel.setting(ctx, PALETTE).await.ok()?)?;
        let pack = &self.manifest.theme;
        if own == Palette::default() || own.check(pack).is_err() {
            return None;
        }
        own.colours(pack, "light", None).remove(MAIN)
    }

    /// The light logo, or whether there is one that is left out.
    async fn logo(&self, ctx: &RequestCtx) -> (Option<Logo>, bool) {
        let own = self.kernel.published_logo(ctx.tenant, "full", "light");
        let Ok(Some(p)) = own.await else {
            return (None, false);
        };
        // Not every mailbox shows a WebP.
        let mime = match p.kind {
            FileKind::Png | FileKind::Jpeg => crate::files::mime(p.kind),
            _ => return (None, true),
        };
        let logo = Logo {
            mime,
            bytes: p.bytes,
        };
        (Some(logo), false)
    }

    async fn footer(&self, ctx: &RequestCtx) -> Option<String> {
        let line = self.kernel.setting(ctx, FOOTER).await.ok()?;
        let line = line.as_str()?.trim();
        (!line.is_empty()).then(|| line.to_string())
    }
}

impl Looks for AgencyLooks {
    fn look<'a>(&'a self, ctx: &'a RequestCtx) -> LookFuture<'a> {
        let whole = async {
            let (logo, logo_left_out) = self.logo(ctx).await;
            Look {
                colour: self.colour(ctx).await,
                logo,
                logo_left_out,
                footer: self.footer(ctx).await,
            }
        };
        let wait = self.kernel.platform_setting(WAIT_MS).ok();
        let wait = Duration::from_millis(wait.and_then(|v| v.as_u64()).unwrap_or_default());
        Box::pin(async move {
            let in_time = tokio::time::timeout(wait, whole).await;
            in_time.unwrap_or_default()
        })
    }
}
