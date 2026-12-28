//! The one binary of the platform image, in one of three roles (ADR 027, `server::role`): `--role api|worker|migrate`
//! or `AP_ROLE`.
//! - Every role loads and validates every pack first: the built-in ones and the external pack directories listed in
//!   `AP_PACKS_PATH` (colon-separated, packs/README.md), then the candidates of `AP_PACKS_CANDIDATE_PATH` (the next
//!   versions of loaded packs, for the operators' dry run only); any refusal stops start-up with the reason and exit code 2.
//! - `migrate` connects with the owner's URL (`MIGRATE_DATABASE_URL`, read by this role only), applies the
//!   migrations this build carries (`kernel::migrate`), and exits: 0 when the database is at this build's version,
//!   1 when a migration failed or was refused.
//! - `api` reads the app role's URL from `DATABASE_URL` and serves HTTP on `LISTEN`, with `/livez` and `/readyz`. It
//!   never runs migrations and runs no background work. It refuses every request without the edge's origin secret
//!   (`AP_ORIGIN_HEADER`, `AP_ORIGIN_SECRET`, `server::origin`) except the health probes, and does not start without
//!   them.
//! - `worker` reads `DATABASE_URL` and runs the background rounds every few seconds: durable jobs (module timers and
//!   automations) and the outbox. It serves nothing. On SIGTERM it drains (`server::worker`): claims nothing more,
//!   finishes or gives back what it holds within `AP_WORKER_GRACE_SECONDS`, and exits 0.
//!
//! - `api` and `worker` check at start-up that `DATABASE_URL`'s role is the restricted app role (not superuser, no
//!   `BYPASSRLS`, owns nothing) and stop with exit code 2 otherwise. A database that does not answer yet is checked
//!   again until it does; meanwhile the worker runs no round and the api serves only its health probes
//!   (`server::role_check`).
//!
//! Sign-in (ADR 006, `server::auth`): the api role verifies the identity provider's tokens (`AP_OIDC_*`, the
//! `identity.*` config keys) and does not start without them. A `testkit` build without `AP_OIDC_ISSUER` uses dev
//! tokens with a key generated at start-up (tests, the seeded demo); a production build has no dev tokens.
use std::sync::Arc;
use std::time::Duration;

use adapter_channels::CaptureChannels;
use kernel::{AccessEngine, Catalog, Kernel, KernelConfig, StaticDirectory, SystemClock};
use kernel_api::Clock;
use server::auth::{Auth, SignIn};
use server::origin::OriginCheck;
use server::role::Role;
use server::role_check::{self, RoleCheck};
use server::{AppState, served};

/// Pause between two background rounds.
const ROUND: Duration = Duration::from_secs(5);

fn exit(msg: impl std::fmt::Display) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}

#[tokio::main]
async fn main() {
    let packs = manifest::load_packs(std::env::var_os("AP_PACKS_PATH").as_deref())
        .unwrap_or_else(|e| exit(format!("packs: {e}")));
    for p in &packs {
        eprintln!("pack {} ({}) {}", p.manifest.pack, p.origin, p.digest);
    }
    let candidates = manifest::load_candidates(
        std::env::var_os("AP_PACKS_CANDIDATE_PATH").as_deref(),
        &packs,
    )
    .unwrap_or_else(|e| exit(format!("candidate packs: {e}")));
    for p in candidates.iter().flatten() {
        eprintln!(
            "candidate pack {} ({}) {}",
            p.manifest.pack, p.origin, p.digest
        );
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let role = Role::select(&args, std::env::var("AP_ROLE").ok().as_deref())
        .unwrap_or_else(|e| exit(format!("role: {e}")));
    eprintln!("role {role}");
    match role {
        Role::Migrate => migrate().await,
        Role::Api => api(packs, candidates).await,
        Role::Worker => worker().await,
    }
}

async fn migrate() {
    let url = std::env::var("MIGRATE_DATABASE_URL")
        .unwrap_or_else(|_| exit("set MIGRATE_DATABASE_URL to the owner role's connection URL"));
    match kernel::migrate::migrate(&url).await {
        Ok(r) => {
            for m in &r.applied {
                eprintln!("applied {m}");
            }
            for m in &r.repeated {
                eprintln!("repeated {m}");
            }
            eprintln!("migrations: at this build's version");
        }
        Err(e) => {
            eprintln!("migrations: {e}");
            std::process::exit(1)
        }
    }
}

/// `packs` and `candidates` are shown to the operators (`/v1/platform/packs`): the api passes them, the worker none.
fn state(
    auth: impl FnOnce(&Kernel) -> Auth,
    packs: Vec<manifest::LoadedPack>,
    candidates: Option<Vec<manifest::LoadedPack>>,
) -> Arc<AppState> {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| exit("set DATABASE_URL to the app role's connection URL"));
    // The kernel serves the tutoring pack. External packs are validated above, so a broken one stops start-up;
    // running a tenant on an external pack needs one catalog per pack (packs/README.md, "Not yet").
    let m = manifest::tutoring();
    let wall: Arc<dyn Clock> = Arc::new(SystemClock);
    #[cfg(feature = "testkit")]
    let test_clock = Arc::new(testkit::ControlledClock::new(wall.clone()));
    #[cfg(feature = "testkit")]
    let clock: Arc<dyn Clock> = test_clock.clone();
    #[cfg(not(feature = "testkit"))]
    let clock = wall;
    let kernel = Kernel::new(
        KernelConfig {
            shared_url: url,
            databases: Default::default(),
            pool_size: 8,
            placement_ttl: Duration::from_secs(30),
        },
        Catalog::from_manifest(m),
        AccessEngine::from_manifest(m).unwrap_or_else(|e| panic!("policies: {e}")),
        Arc::new(StaticDirectory::default()),
        clock.clone(),
    )
    .unwrap_or_else(|e| panic!("kernel: {e}"))
    .with_manifest(m)
    .with_packs(packs, candidates)
    .roles_from_tenant_data()
    .unwrap_or_else(|e| panic!("kernel: {e}"));
    // The providers a tenant may connect (ADR 037), each declared by its adapter.
    let kernel = kernel
        .with_providers(vec![
            adapter_ai::simulator::DECLARATION,
            adapter_calendar::simulator::DECLARATION,
            adapter_crm::simulator::DECLARATION,
            adapter_channels::sms::simulator::DECLARATION,
            adapter_training::simulator::DECLARATION,
            adapter_content::simulator::DECLARATION,
            adapter_channels::push::simulator::DECLARATION,
            adapter_channels::email::simulator::DECLARATION,
        ])
        .and_then(|k| {
            k.with_testers(vec![
                Arc::new(adapter_ai::simulator::Simulator),
                Arc::new(adapter_calendar::simulator::Simulator::default()),
                Arc::new(adapter_crm::simulator::Simulator::default()),
            ])
        })
        .unwrap_or_else(|e| panic!("kernel: {e}"));
    // Tenant secrets (ADR 034): sealed with the deployment's keys; unset, none is stored. Invalid keys stop start-up.
    let kernel = match std::env::var("AP_SECRETS_KEYS")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        None => kernel,
        Some(v) => kernel.with_secrets(
            kernel::secrets::Keyring::parse(&v).unwrap_or_else(|e| exit(format!("secrets: {e}"))),
        ),
    };
    // Family codes are kept under the deployment's key (f-family-code); unset, they are off. An invalid key stops start-up.
    let kernel = match std::env::var("AP_FAMILY_CODE_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        None => kernel,
        Some(v) => kernel
            .with_family_code_key(&v)
            .unwrap_or_else(|e| exit(format!("family codes: {e}"))),
    };
    // A schedule's fan-out filter that does not check against its table stops start-up, not a firing; a
    // measure's too, not a dashboard.
    // And a module's write check that nobody registered (every role writes through the same kernel).
    server::register_write_checks(&kernel, clock.clone(), m);
    kernel
        .check_fanout_filters()
        .and_then(|()| kernel.check_metrics())
        .and_then(|()| kernel.check_write_checks())
        .unwrap_or_else(|e| panic!("kernel: {e}"));
    // A command check the pack declares that no module runs stops start-up (ADR 047): it would refuse every run.
    server::install_checks(&kernel);
    let unhandled = kernel.unhandled_checks();
    if !unhandled.is_empty() {
        panic!("kernel: command checks no module runs: {unhandled:?}");
    }
    let auth = auth(&kernel);
    Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(
            m.blueprint(mod_occurrences::BLUEPRINT)
                .cloned()
                .unwrap_or_else(|| panic!("pack")),
        ),
        auth,
        edge: Default::default(),
        #[cfg(feature = "testkit")]
        test_clock,
    })
}

/// Whether the api role signs in with the identity provider (always, except testkit builds without
/// `AP_OIDC_ISSUER`, which use dev tokens).
fn signs_in_with_idp() -> bool {
    !cfg!(feature = "testkit") || std::env::var("AP_OIDC_ISSUER").is_ok()
}

/// The api role's sign-in: the identity provider, or (testkit builds without `AP_OIDC_ISSUER`) dev tokens.
fn sign_in(kernel: &Kernel) -> Auth {
    #[cfg(feature = "testkit")]
    if !signs_in_with_idp() {
        eprintln!("sign-in: dev tokens (testkit build, AP_OIDC_ISSUER unset)");
        return server::DevAuth::generate().into();
    }
    let s = SignIn::from_env(|k| kernel.setting_at_start(k))
        .unwrap_or_else(|e| exit(format!("sign-in: {e}")));
    eprintln!("sign-in: OIDC issuer {}", s.verifier.config().issuer);
    Auth::Oidc(Box::new(s))
}

/// Stops start-up (exit code 2) when the database role is one RLS does not hold: a superuser, an owner, a
/// `BYPASSRLS` role or one that can `SET ROLE` to any of these (`server::role_check`).
fn refuse(e: kernel::KernelError) -> ! {
    exit(format!("database role: {e}"))
}

async fn api(packs: Vec<manifest::LoadedPack>, candidates: Option<Vec<manifest::LoadedPack>>) {
    // A partial or invalid video setup stops start-up instead of failing every call later.
    server::api::video::from_env().unwrap_or_else(|e| exit(e));
    server::lookup::from_env().unwrap_or_else(|e| exit(e));
    // Without the edge's origin secret configured, the api would serve requests that bypassed the edge.
    let origin = OriginCheck::from_env().unwrap_or_else(|e| exit(format!("origin: {e}")));
    // Without a valid client-address header, invitation redeems would share one limit window: stop before the
    // database, like the origin check (read again with the rest of sign-in below).
    if signs_in_with_idp() {
        let h = server::auth::address_header_from_env()
            .unwrap_or_else(|e| exit(format!("sign-in: {e}")));
        // The header's name is configuration, never a value: logged once, so a deployment shows what it trusts.
        eprintln!("sign-in: client address from header {h}");
    }
    let state = state(sign_in, packs, candidates);
    // Listen at once (`/livez`); every other route waits for the role check, retried until the database answers.
    let role = RoleCheck::new();
    let (check, kernel) = (role.clone(), state.kernel.clone());
    tokio::spawn(async move {
        if let Err(e) = check.until_checked(&kernel, role_check::RETRY).await {
            refuse(e)
        }
    });
    let addr = std::env::var("LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("bind {addr}: {e}"));
    eprintln!("listening on {addr}");
    // No peer address is read: the redeem limit keys on the edge's client-address header only (`auth.rs`).
    if let Err(e) = axum::serve(listener, served(state, origin, role)).await {
        eprintln!("server: {e}");
    }
}

async fn worker() {
    // One listener from the first line on, for the role check and the loop: a stop at any moment is seen.
    let stop = server::worker::stop_signal().unwrap_or_else(|e| exit(format!("signal: {e}")));
    tokio::pin!(stop);
    server::api::video::from_env().unwrap_or_else(|e| exit(e));
    let grace = server::worker::grace_from_env().unwrap_or_else(|e| exit(e));
    let state = state(|_| Auth::Closed, vec![], None);
    // No round runs before the role check has passed; it is retried until the database answers. A stop meanwhile
    // has nothing to drain.
    let role = RoleCheck::new();
    tokio::select! {
        r = role.until_checked(&state.kernel, role_check::RETRY) => r.unwrap_or_else(|e| refuse(e)),
        _ = &mut stop => {
            eprintln!("worker stopped before the role check passed");
            return;
        }
    }
    let jobs = server::worker::Jobs::new(&state)
        .unwrap_or_else(|e| exit(format!("worker: {}", e.reason())));
    eprintln!("worker running");
    let (how, released) = server::worker::run(&jobs, ROUND, grace, stop).await;
    match released {
        Some(n) => eprintln!("worker drained ({how:?}): {n} held row(s) given back"),
        None => eprintln!(
            "worker drained ({how:?}): the release ran out of time; held rows wait for their leases"
        ),
    }
}
