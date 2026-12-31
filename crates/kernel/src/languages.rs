//! f-app-language: the languages an agency offers in its apps (`tenant.languages`, none: no choice) and the one
//! they open in (`tenant.default_language`, else the first offered), for its members (Cedar `view` on `Languages`).

use kernel_api::{ConfigKey, PortResult, RequestCtx};

use crate::{Kernel, KernelError};

const LANGUAGES: ConfigKey = ConfigKey("tenant.languages");
pub(crate) const DEFAULT_LANGUAGE: ConfigKey = ConfigKey("tenant.default_language");

/// The reader's agency's languages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppLanguages {
    /// In the agency's order; empty: no choice.
    pub offered: Vec<String>,
    pub default: String,
}

impl Kernel {
    /// The caller's agency's languages (Cedar `view` on `Languages`; else `Forbidden`).
    pub async fn app_languages(&self, ctx: &RequestCtx) -> PortResult<AppLanguages> {
        Ok(self.k_app_languages(ctx).await?)
    }

    async fn k_app_languages(&self, ctx: &RequestCtx) -> Result<AppLanguages, KernelError> {
        let now = self.clock.now(ctx.tenant).timestamp();
        let s = self.open(ctx, false).await?;
        if !s
            .engine
            .languages_allowed(ctx.tenant, ctx.actor, &s.principal, now)
        {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        let r = async {
            let offered: Vec<String> = self
                .setting_in(&s.tx, ctx.tenant, LANGUAGES)
                .await?
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(String::from))
                .collect();
            let set = self.setting_in(&s.tx, ctx.tenant, DEFAULT_LANGUAGE).await?;
            let set = set.as_str().unwrap_or_default().to_string();
            let default = match offered.first() {
                Some(first) if !offered.contains(&set) => first.clone(),
                _ => set,
            };
            Ok(AppLanguages { offered, default })
        }
        .await;
        self.finish(s, r).await
    }
}
