//! HTTP edge for slice 1. Every handler builds a `RequestCtx` from the verified token (tenant and actor) and an
//! optional `X-Acting-For` subject, calls a module through ports, and maps every error to a problem document
//! `{code, params, status}` whose code is declared in the reason registry (ADR 024).
mod activity;
pub mod api;
mod assignment;
pub mod assisted;
pub mod auth;
pub mod board;
mod booking;
pub mod bulk;
pub mod chat;
pub mod children;
pub mod client;
pub mod config_messages;
pub mod config_modules;
pub mod config_theme;
pub mod contact_codes;
mod content;
pub mod devices;
pub mod diagnostics;
pub mod edge;
pub mod erasures;
pub mod failed_messages;
pub mod family_codes;
pub mod file_dates;
pub mod files;
pub mod filter_catalogue;
pub mod guests;
pub mod health;
pub mod help_chat;
pub mod history;
pub mod inbound;
pub mod inbox;
mod invite;
pub mod landing;
pub mod languages;
pub mod look;
pub mod lookup;
pub mod matching;
pub mod memberships;
pub mod message_look;
mod modules;
pub mod offline;
pub mod oidc;
pub mod onboarding;
pub mod origin;
mod pairs;
pub mod platform;
mod popularity;
pub mod popups;
pub mod prefs;
pub mod providers;
pub mod rating;
pub mod records;
pub mod reports;
pub mod role;
pub mod role_check;
pub mod screens;
pub mod session_assistant;
pub mod settings;
pub mod settings_access;
pub mod settings_automations;
pub mod settings_connections;
pub mod settings_drafts;
pub mod settings_explain;
pub mod settings_form_rules;
pub mod settings_overlay;
pub mod settings_secrets;
pub mod sign_ins;
pub mod signin;
pub mod signup;
#[cfg(feature = "testkit")]
pub mod testapi;
pub mod ui;
pub mod usage;
pub mod watch;
pub mod web_signin;
pub mod worker;

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::{DispatchReport, Dispatcher, Kernel};
use kernel_api::{Clock, PortError, PortResult, RequestCtx, Settings, TenantId};
use manifest::Manifest;
use mod_matching::Matching;
use mod_occurrences::derived::{Derivation, OccurrenceTimers};
use mod_occurrences::periods::Periods;
use mod_occurrences::reports::Reports;
use mod_occurrences::series::Planner;
use mod_onboarding::Onboarding;

pub use auth::Auth;
#[cfg(feature = "testkit")]
pub use auth::{DevAuth, OPERATOR_ISSUER};

/// What the handlers share. Ports are `Arc`s of one kernel and the adapters.
pub struct AppState {
    pub kernel: Arc<Kernel>,
    /// Channel capture: the dispatcher's default and fallback sink (no provider adapter is wired yet, so every
    /// channel is captured whatever the tenant's environment).
    pub channels: Arc<CaptureChannels>,
    pub clock: Arc<dyn Clock>,
    pub manifest: &'static Manifest,
    /// The pack's occurrence blueprint (checked present when the state is built).
    pub occurrence_blueprint: Arc<manifest::Blueprint>,
    /// How requests sign in: the identity provider, or dev tokens under `testkit`.
    pub auth: Auth,
    /// Edge rate limits and their per-tenant values (ADR 026).
    pub edge: edge::EdgeLimiter,
    #[cfg(feature = "testkit")]
    pub test_clock: Arc<testkit::ControlledClock>,
}

pub type Shared = Arc<AppState>;

/// The series planner as wired here: the kernel for records and settings (it plans the occurrences' timer jobs).
pub type AppPlanner = Planner<Arc<Kernel>, Arc<Kernel>>;
/// The reporting module as wired here.
pub type AppReporting = mod_reports::Reporting<Arc<Kernel>, Arc<Kernel>, Arc<dyn Clock>>;
/// The derived-status runner as wired here (its messages go to the kernel outbox).
pub type AppDerivation = Derivation<Arc<Kernel>, Arc<Kernel>>;
/// The durable job runner as wired here: automations, and the modules' timer jobs.
pub type AppRunner = kernel::Automations<AppTimers>;

/// The modules' timer jobs: each kind is taken by the module that declares it.
pub struct AppTimers {
    occurrences: OccurrenceTimers,
    sections: mod_reports::settled::SectionTimers,
}

impl kernel_api::TimerHandler for AppTimers {
    fn handles(&self, kind: &str) -> bool {
        self.occurrences.handles(kind) || self.sections.handles(kind)
    }

    async fn run<U: kernel_api::Records + kernel_api::Settings>(
        &self,
        unit: &U,
        ctx: &kernel_api::RequestCtx,
        job: &kernel_api::TimerJob,
    ) -> Result<(), PortError> {
        if self.sections.handles(&job.kind) {
            self.sections.run(unit, ctx, job).await
        } else {
            self.occurrences.run(unit, ctx, job).await
        }
    }
}

/// The pack's templates (`messaging.yaml`) with their texts (`i18n`), for the channels' adapters.
pub struct PackTexts(pub &'static Manifest);

impl adapter_channels::wording::Texts for PackTexts {
    fn template(&self, m: &kernel_api::Message) -> Option<adapter_channels::wording::Template> {
        let label = |key: &str| {
            let text = self.0.label_in(key, m.locale.as_deref());
            text.map(String::from)
        };
        let t = self.0.template(&m.template)?;
        let v = t.variants.iter().find(|v| v.id == m.variant)?;
        let dates = t.variables.iter().filter_map(|(name, ty)| {
            let date = matches!(ty, manifest::VarType::Date);
            Some((name.clone(), label("message.format.date").filter(|_| date)?))
        });
        Some(adapter_channels::wording::Template {
            text: label(&v.text)?,
            subject: label(&format!("{}.subject", v.text))
                .or_else(|| label("message.email_subject"))?,
            dates: dates.collect(),
        })
    }
}

/// Installs the modules' command checks on `kernel` (ADR 047): once, whoever calls first; every later call changes
/// nothing. Every way the host runs module code or serves a route calls it, so no path runs a command unchecked.
pub fn install_checks(kernel: &Kernel) {
    kernel.install_checks(mod_occurrences::closed::OccurrenceChecks::new(calendar));
}

/// Who the scheduling module reads the holidays as.
pub(crate) fn calendar(t: kernel_api::TenantId) -> kernel_api::RequestCtx {
    kernel::automations::principal_ctx(t, mod_occurrences::holidays::PRINCIPAL)
}

impl AppState {
    pub fn planner(&self) -> Result<AppPlanner, PortError> {
        install_checks(&self.kernel);
        Planner::new(
            self.kernel.clone(),
            self.kernel.clone(),
            self.clock.clone(),
            self.manifest,
            calendar,
        )
    }
    pub fn derivation(&self) -> Result<AppDerivation, PortError> {
        install_checks(&self.kernel);
        let d = Derivation::new(
            self.kernel.clone(),
            self.kernel.clone(),
            self.clock.clone(),
            self.manifest,
        )?;
        Ok(if api::video::enabled() {
            d.with_rooms(adapter_video::livekit::LiveKitRooms::link_of)
        } else {
            d
        })
    }
    /// The email channel: the pack's texts in each agency's own look.
    pub fn email(&self) -> adapter_channels::email::EmailGate<Arc<Kernel>> {
        use adapter_channels::email;
        let looks = message_look::AgencyLooks {
            kernel: self.kernel.clone(),
            manifest: self.manifest,
        };
        email::EmailGate::new(
            self.kernel.clone(),
            Box::new(PackTexts(self.manifest)),
            Box::new(looks),
            providers::emails(),
        )
    }
    /// The outbox dispatcher: SMS, email and push over the tenant's connections, capture for every other channel until
    /// its adapter is registered here with `with_adapter`. The tenant's environment decides whether an adapter is
    /// reached.
    pub fn dispatcher(&self) -> Result<Dispatcher, PortError> {
        use adapter_channels::sms;
        install_checks(&self.kernel);
        let capture: Arc<dyn kernel_api::Channels> = self.channels.clone();
        let texts = || Box::new(PackTexts(self.manifest));
        let sms = sms::Gate::new(self.kernel.clone(), texts(), providers::texts());
        let push =
            adapter_channels::push::Gate::new(self.kernel.clone(), texts(), providers::pushes());
        Ok(Dispatcher::new(self.kernel.clone(), capture)?
            .with_adapter("sms", Arc::new(sms))
            .with_adapter("email", Arc::new(self.email()))
            .with_adapter("push", Arc::new(push)))
    }
    /// Sends what is due in every tenant's outbox. Returns the failures per tenant.
    pub async fn dispatch_due(&self) -> Vec<(kernel_api::TenantId, PortError)> {
        install_checks(&self.kernel);
        let d = match self.dispatcher() {
            Ok(d) => d,
            Err(e) => return vec![(kernel_api::TenantId(kernel_api::Uuid::nil()), e)],
        };
        d.dispatch_all()
            .await
            .into_iter()
            .filter_map(|(t, r)| r.err().map(|e| (t, e)))
            .collect()
    }
    /// Sends what is due in one tenant's outbox.
    pub async fn dispatch_tenant(
        &self,
        tenant: kernel_api::TenantId,
    ) -> Result<DispatchReport, PortError> {
        install_checks(&self.kernel);
        self.dispatcher()?.drain(tenant).await
    }
    /// The onboarding module (ADR 032) on the kernel's records.
    pub async fn onboarding(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<Onboarding<Arc<Kernel>, Arc<Kernel>>> {
        install_checks(&self.kernel);
        let waits = Settings::setting(&*self.kernel, ctx, mod_onboarding::STEPS).await?;
        let waits = waits.as_array().into_iter().flatten();
        let waits = waits.filter_map(|s| s.as_str().map(String::from)).collect();
        Ok(Onboarding::new(
            self.kernel.clone(),
            self.kernel.clone(),
            self.manifest,
            waits,
        ))
    }
    /// The matching module (ADR 022) on the kernel's records and settings.
    pub fn matching(&self) -> Matching<Arc<Kernel>, Arc<Kernel>> {
        install_checks(&self.kernel);
        Matching::new(
            self.kernel.clone(),
            self.kernel.clone(),
            self.clock.clone(),
            self.manifest,
        )
    }
    /// Refuses a command the generic command edges may not run: one a module runs inside its own unit of work
    /// (`module_only`, for example a capacity take that must pay for an accept). The answer is the kernel's for a
    /// command that does not exist.
    pub(crate) fn edge_command(&self, entity_or_table: &str, command: &str) -> Result<(), Problem> {
        let b = self
            .manifest
            .blueprint(entity_or_table)
            .or_else(|| self.manifest.blueprint_for_table(entity_or_table));
        if b.and_then(|b| b.commands.get(command))
            .is_some_and(|c| c.module_only)
        {
            return Err(Problem(PortError::Invalid(
                kernel_api::Reason::new("command.unknown")
                    .with("entity", entity_or_table)
                    .with("command", command),
            )));
        }
        Ok(())
    }
    pub fn periods(&self) -> Periods<Arc<Kernel>, Arc<Kernel>> {
        install_checks(&self.kernel);
        Periods::new(self.kernel.clone(), self.kernel.clone())
    }
    /// The reporting module (planning step 13) on the kernel's records and settings.
    pub fn reporting(&self) -> Result<AppReporting, PortError> {
        install_checks(&self.kernel);
        mod_reports::Reporting::new(
            self.kernel.clone(),
            self.kernel.clone(),
            self.clock.clone(),
            self.manifest,
        )
    }
    pub fn reports(&self) -> Result<Reports<Arc<Kernel>>, PortError> {
        install_checks(&self.kernel);
        Reports::new(self.kernel.clone(), self.manifest)
    }

    /// The durable job runner: automation jobs and the modules' timer jobs, from the kernel's job table.
    pub fn runner(&self) -> Result<AppRunner, PortError> {
        install_checks(&self.kernel);
        let timers = AppTimers {
            occurrences: OccurrenceTimers::new(self.clock.clone(), self.manifest)?,
            sections: mod_reports::settled::SectionTimers::new(self.clock.clone(), self.manifest)?,
        };
        Ok(kernel::Automations::new(self.kernel.clone()).with_timers(timers))
    }

    /// One bounded round of durable jobs (automations and module timers) for every tenant (docs/automations.md).
    /// Returns the failures.
    pub async fn run_jobs(&self) -> Vec<(TenantId, PortError)> {
        install_checks(&self.kernel);
        let r = match self.runner() {
            Ok(r) => r,
            Err(e) => return vec![(TenantId(kernel_api::Uuid::nil()), e)],
        };
        r.run_all()
            .await
            .into_iter()
            .filter_map(|(t, r)| r.err().map(|e| (t, e)))
            .collect()
    }

    /// Pauses the remote pairs of `tenant` that have had no session for a while, and resumes those that have one again,
    /// where the agency asks for it (once a day, `worker`). Answers both.
    pub async fn sweep_quiet_pairs(
        &self,
        tenant: TenantId,
    ) -> Result<mod_occurrences::idle::Swept, PortError> {
        self.quiet_pairs().sweep(&quiet_ctx(tenant)).await
    }

    pub(crate) fn quiet_pairs(
        &self,
    ) -> mod_occurrences::idle::QuietPairs<Arc<Kernel>, Arc<Kernel>> {
        mod_occurrences::idle::QuietPairs {
            records: self.kernel.clone(),
            settings: self.kernel.clone(),
            clock: self.clock.clone(),
            manifest: self.manifest,
        }
    }

    /// Opens the assessments due today for the people of `tenant` who serve a commitment, where the agency asks for it
    /// (`worker`: everyone's each hour, those of the people just changed each minute).
    pub async fn open_moments(
        &self,
        tenant: TenantId,
        look: mod_reports::moments::Look,
    ) -> Result<mod_reports::moments::Opened, PortError> {
        self.moments().open(&moments_ctx(tenant), look).await
    }

    pub(crate) fn moments(&self) -> mod_reports::moments::Moments<Arc<Kernel>, Arc<Kernel>> {
        mod_reports::moments::Moments {
            records: self.kernel.clone(),
            settings: self.kernel.clone(),
            clock: self.clock.clone(),
            manifest: self.manifest,
        }
    }

    /// Opens today's daily report of each school of `tenant` that had a session, where the agency asks for it (`worker`).
    pub async fn open_daily_reports(
        &self,
        tenant: TenantId,
    ) -> Result<mod_reports::daily::Opened, PortError> {
        self.daily().open(&daily_ctx(tenant)).await
    }

    pub(crate) fn daily(&self) -> mod_reports::daily::Daily<Arc<Kernel>, Arc<Kernel>> {
        mod_reports::daily::Daily {
            records: self.kernel.clone(),
            settings: self.kernel.clone(),
            clock: self.clock.clone(),
            manifest: self.manifest,
        }
    }

    /// Runs one tenant's due jobs until none is left (test API). A timer job of a module that is off for the
    /// tenant is kept (deferred) and runs once the module is on again (gap 4).
    pub async fn drain_jobs(&self, tenant: TenantId) -> Result<kernel::RunReport, PortError> {
        install_checks(&self.kernel);
        self.runner()?.drain(tenant).await
    }
}

/// The principal that pauses quiet pairs, in `tenant`.
pub(crate) fn quiet_ctx(tenant: TenantId) -> kernel_api::RequestCtx {
    kernel::automations::principal_ctx(tenant, mod_occurrences::idle::PRINCIPAL)
}

/// The principal that opens the assessments of who serves a commitment, in `tenant`.
pub(crate) fn moments_ctx(tenant: TenantId) -> kernel_api::RequestCtx {
    kernel::automations::principal_ctx(tenant, mod_reports::moments::PRINCIPAL)
}

/// The principal that opens the daily reports, in `tenant`.
pub(crate) fn daily_ctx(tenant: TenantId) -> kernel_api::RequestCtx {
    kernel::automations::principal_ctx(tenant, mod_reports::daily::PRINCIPAL)
}

/// A port error as an HTTP problem. The status comes from the reason registry.
pub struct Problem(pub PortError);

impl From<PortError> for Problem {
    fn from(e: PortError) -> Self {
        Problem(e)
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let r = self.0.reason();
        let decl = manifest::tutoring().reason(&r.code);
        // Every refusal of the answer with its declared status (planning step 5: a write answers all its field,
        // input, rule, guard and lock refusals at once); the first is the top-level `code`.
        let each: Option<Vec<serde_json::Value>> = r
            .clone()
            .each()
            .into_iter()
            .map(|x| {
                let d = manifest::tutoring().reason(&x.code)?;
                Some(serde_json::json!({ "code": x.code, "params": x.params, "status": d.status }))
            })
            .collect();
        let declared = decl.map(|d| d.status).filter(|_| each.is_some());
        let retryable = decl.is_some_and(|d| d.retryable);
        let status = declared
            .and_then(|s| StatusCode::from_u16(s).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        // An undeclared code (any of them) is a bug: it is reported as one, never passed through.
        let (code, params, errors) = match each {
            Some(errors) if declared.is_some() => (r.code, serde_json::json!(r.params), errors),
            _ => {
                let internal = serde_json::json!({ "code": kernel_api::INTERNAL, "params": {}, "status": 500 });
                (
                    kernel_api::INTERNAL.to_string(),
                    serde_json::json!({}),
                    vec![internal],
                )
            }
        };
        let mut body = serde_json::json!({
            "code": code, "params": params, "status": status.as_u16(), "errors": errors,
        });
        if retryable && declared.is_some() {
            body["retryable"] = true.into();
        }
        (status, Json(body)).into_response()
    }
}

/// Builds the router (`/v1` API, plus `/test` with the `testkit` feature), behind the edge limits. Unknown routes,
/// and routes of a module that is off for the caller's tenant, answer `route.not_found` (404). The health routes
/// (`/livez`, `/readyz`) are merged after the layers: probes carry no token and are not rate-limited. No origin
/// check: in-process callers and tests; the `api` role serves [`served`].
pub fn app(state: Shared) -> axum::Router {
    app_with(state, ui::Builds::from_env())
}

/// [`app`] with the given builds in place of the environment's.
pub fn app_with(state: Shared, builds: ui::Builds) -> axum::Router {
    install_checks(&state.kernel);
    register_write_checks(&state.kernel, state.clock.clone(), state.manifest);
    routes(state.clone(), builds)
        .merge(health::routes())
        .with_state(state)
}

/// Registers the write checks of the modules this host mounts (`provides.write_checks`): without one, the kernel
/// refuses the writes the module judges. Every role that writes calls it at start ([`app`] does too, once more).
pub fn register_write_checks(kernel: &Kernel, clock: Arc<dyn Clock>, man: &'static Manifest) {
    kernel.register_write_check(Arc::new(mod_matching::write_check::OutcomeCheck::new(
        clock, man,
    )));
}

/// What the `api` role serves: [`app`] behind the origin check (ADR 027), outermost, so a request that did not
/// come through the edge reaches no limit, gate, handler or fallback; then behind the app-role check
/// ([`role_check`]), so nothing reaches the database before the role is known to be one RLS holds. Only the health
/// probes are outside both.
pub fn served(
    state: Shared,
    origin: origin::OriginCheck,
    role: Arc<role_check::RoleCheck>,
) -> axum::Router {
    routes(state.clone(), ui::Builds::from_env())
        .layer(axum::middleware::from_fn_with_state(
            role,
            role_check::guard,
        ))
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(origin),
            origin::guard,
        ))
        .merge(health::routes())
        .with_state(state)
}

fn routes(state: Shared, builds: ui::Builds) -> axum::Router<Shared> {
    let r = api::routes()
        .merge(assisted::routes())
        .merge(records::routes())
        .merge(board::routes())
        .merge(watch::routes())
        .merge(guests::routes())
        .merge(rating::routes())
        .merge(chat::routes())
        .merge(bulk::routes())
        .merge(pairs::routes())
        .merge(lookup::routes())
        .merge(booking::routes())
        .merge(activity::routes())
        .merge(popularity::routes())
        .merge(assignment::routes())
        .merge(history::routes())
        .merge(sign_ins::routes())
        .merge(files::routes())
        .merge(file_dates::routes())
        .merge(inbound::routes())
        .merge(content::routes())
        .merge(inbox::routes())
        .merge(popups::routes())
        .merge(languages::routes())
        .merge(diagnostics::routes())
        .merge(failed_messages::routes())
        .merge(prefs::routes())
        .merge(client::routes())
        .merge(landing::routes())
        .merge(offline::routes())
        .merge(devices::routes())
        .merge(config_messages::routes())
        .merge(config_modules::routes())
        .merge(config_theme::routes())
        .merge(matching::routes())
        .merge(platform::routes(state.clone()))
        .merge(onboarding::routes())
        .merge(reports::routes())
        .merge(settings::routes())
        .merge(settings_connections::routes())
        .merge(settings_access::routes())
        .merge(settings_automations::routes())
        .merge(settings_drafts::routes())
        .merge(settings_form_rules::routes())
        .merge(settings_overlay::routes())
        .merge(settings_explain::routes())
        .merge(settings_secrets::routes())
        .merge(screens::routes())
        .merge(help_chat::routes())
        .merge(session_assistant::routes())
        .merge(signin::routes())
        .merge(signup::routes())
        .merge(contact_codes::routes())
        .merge(memberships::routes())
        .merge(children::routes())
        .merge(invite::routes())
        .merge(erasures::routes())
        .merge(family_codes::routes())
        .merge(ui::routes(&builds, &state))
        .merge(usage::routes())
        .merge(filter_catalogue::routes());
    #[cfg(feature = "testkit")]
    let r = r.merge(testapi::routes());
    // Routes of a module that is off for the caller's tenant answer like unknown ones (gap 4).
    r.route_layer(axum::middleware::from_fn_with_state(
        state.clone(),
        modules::gate,
    ))
    .fallback(modules::fallback)
    // The edge owns the body limit (declared, per tenant), so the extractors' fixed default is off.
    .layer(axum::extract::DefaultBodyLimit::disable())
    // Rate and body limits run before any route, gate or fallback (ADR 026).
    .layer(axum::middleware::from_fn_with_state(state, edge::guard))
}

/// Context from the request headers.
/// The edge's sign-in of this request (`SignedIn`) when it ran, with the request's acting-for subject; otherwise
/// signs in here.
pub(crate) async fn ctx(
    s: &AppState,
    headers: &axum::http::HeaderMap,
    signed: Option<&auth::SignedIn>,
) -> Result<RequestCtx, Problem> {
    Ok(match signed {
        Some(si) => si.with_acting_for(headers)?,
        None => s.auth.verify(&s.kernel, headers).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use kernel_api::Reason;

    async fn body(e: PortError) -> (u16, serde_json::Value) {
        let r = Problem(e).into_response();
        let status = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&b).unwrap())
    }

    /// A reason declared `retryable` tells the client so; other refusals do not (rule R2, C12).
    #[tokio::test]
    async fn retryable_reasons_say_so() {
        let (s, b) = body(PortError::Refused(Reason::new("write.contended"))).await;
        assert_eq!((s, &b["retryable"]), (409, &serde_json::json!(true)));
        let (s, b) = body(PortError::Refused(Reason::new("record.duplicate"))).await;
        assert_eq!(s, 409);
        assert!(b.get("retryable").is_none(), "{b}");
    }

    /// Several refusals are one answer: the first is the top-level code (and status), `errors` lists them all with
    /// their declared statuses; one undeclared code among them makes the whole answer internal.
    #[tokio::test]
    async fn every_refusal_of_an_answer_is_listed() {
        let two = Reason::gather([
            Reason::new("field.too_long").with("field", "title"),
            Reason::new("field.missing").with("field", "site_id"),
        ])
        .unwrap();
        let (s, b) = body(PortError::Invalid(two.clone())).await;
        assert_eq!((s, b["code"].as_str()), (422, Some("field.too_long")));
        let codes: Vec<(&str, &str, u64)> = b["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["code"].as_str().unwrap(),
                    e["params"]["field"].as_str().unwrap(),
                    e["status"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            codes,
            [
                ("field.too_long", "title", 422),
                ("field.missing", "site_id", 422)
            ],
            "not every refusal is in the answer: {b}"
        );
        let (s, b) = body(PortError::Refused(Reason::new("record.duplicate"))).await;
        assert_eq!((s, b["errors"].as_array().map(Vec::len)), (409, Some(1)));
        let mut leak = two;
        // Built at run time: a literal code would be read as one the server uses (registry fitness).
        leak.also.push(Reason::new(&["not", "declared"].join(".")));
        let (s, b) = body(PortError::Invalid(leak)).await;
        assert_eq!(
            (s, b["code"].as_str()),
            (500, Some(kernel_api::INTERNAL)),
            "an undeclared code among the refusals passed through: {b}"
        );
        assert_eq!(b["errors"].as_array().map(Vec::len), Some(1), "{b}");
        assert!(
            !b.to_string().contains("title"),
            "an undeclared code passed through: {b}"
        );
    }
}
