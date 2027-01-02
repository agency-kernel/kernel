//! The `worker` role's loop and its drain on SIGTERM (ADR 027).
//!
//! Every few seconds a round runs the durable jobs (automations and module timers) and the outbox, each claimed
//! with skip-locked row claims under a database-time lease (`kernel` lease core). On a shutdown signal:
//! 1. the stop is requested at once: no tenant, claim or claimed row is started any more; the job or message in
//!    hand finishes, and the claimed ones not started are given back (pending, due as before, attempt not
//!    counted), so another worker takes them without waiting for a lease;
//! 2. the round is given the grace period (`AP_WORKER_GRACE_SECONDS`) less a share kept for step 3 to finish; past
//!    it, it is cut off: a job's transaction rolls back with it;
//! 3. every job, outbox row and check row this worker still holds is given back (`Automations::release_held`,
//!    `Dispatcher::release_held`), within what is left of the grace period. The row in hand when the round was cut
//!    off is not: a message cut off mid-send may have been sent, so it waits for its lease like a crashed
//!    worker's.
//!
//! The whole drain, release included, ends within the grace period from the signal.
//!
//! Once an hour a round also deletes each tenant's client diagnostics and sign-ins past its retention (kernel
//! `diagnostics`, `sign_ins`).
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::crm::CrmSync;
use kernel::training::Enrolment;
use kernel::{Dispatcher, Kernel, Stop};
use kernel_api::{PortError, TenantId};
use mod_occurrences::idle::QuietPairs;
use mod_reports::daily::Daily;
use mod_reports::moments::{Look, Moments};

use crate::{AppRunner, AppState};

/// Default grace period when `AP_WORKER_GRACE_SECONDS` is not set: shorter than the termination grace of the
/// platforms we deploy on, so the release step still runs before the process is killed.
const DEFAULT_GRACE: Duration = Duration::from_secs(20);

/// Bounds of `AP_WORKER_GRACE_SECONDS` (`config/env.yaml`): at least time for one release, at most what a platform
/// waits before it kills a stopping component.
pub const GRACE_SECONDS: std::ops::RangeInclusive<u64> = 2..=120;

/// The grace period from `AP_WORKER_GRACE_SECONDS` (whole seconds, within [`GRACE_SECONDS`]), else the default.
pub fn grace_from_env() -> Result<Duration, String> {
    parse_grace(std::env::var("AP_WORKER_GRACE_SECONDS").ok().as_deref())
}

fn parse_grace(v: Option<&str>) -> Result<Duration, String> {
    let Some(v) = v else {
        return Ok(DEFAULT_GRACE);
    };
    match v.parse::<u64>() {
        Ok(n) if GRACE_SECONDS.contains(&n) => Ok(Duration::from_secs(n)),
        _ => Err(format!(
            "AP_WORKER_GRACE_SECONDS={v:?} is not a whole number of seconds from {} to {}",
            GRACE_SECONDS.start(),
            GRACE_SECONDS.end()
        )),
    }
}

/// The share of the grace period kept for the release after a cut-off round.
fn release_share(grace: Duration) -> Duration {
    grace / 4
}

/// What the loop drives: one round, the stop request, and the final release.
pub trait Rounds {
    /// One bounded round; the failures, as lines to log.
    fn round(&self) -> impl Future<Output = Vec<String>>;
    /// Asks the runners to stop (claim nothing more, start nothing claimed).
    fn stop(&self);
    /// Gives back what is still held; how many.
    fn release_held(&self) -> impl Future<Output = usize>;
}

/// How the loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drained {
    /// The signal came between rounds.
    Idle,
    /// The round in progress finished within the grace period.
    Finished,
    /// The round in progress was cut off at the end of the grace period.
    CutOff,
}

/// Completes once the process is asked to stop: SIGTERM (the platform stopping the component) or SIGINT (Ctrl-C). It
/// listens from this call, not from its first poll, so a signal sent before anyone waits is kept. A listener made after
/// a signal never sees it: a process makes one, first thing, and uses it for every wait.
pub fn stop_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
    })
}

/// Runs rounds every `every` until `shutdown` completes, then drains (see the module) within `grace` of the
/// signal. The count of rows given back, `None` when the release itself ran out of time.
pub async fn run<R: Rounds>(
    r: &R,
    every: Duration,
    grace: Duration,
    shutdown: impl Future<Output = ()>,
) -> (Drained, Option<usize>) {
    tokio::pin!(shutdown);
    let (how, deadline) = loop {
        tokio::select! {
            _ = &mut shutdown => break (Drained::Idle, tokio::time::Instant::now() + grace),
            _ = tokio::time::sleep(every) => {}
        }
        let round = r.round();
        tokio::pin!(round);
        tokio::select! {
            failures = &mut round => {
                for f in failures {
                    eprintln!("{f}");
                }
            }
            _ = &mut shutdown => {
                r.stop();
                let deadline = tokio::time::Instant::now() + grace;
                let cut = deadline - release_share(grace);
                break match tokio::time::timeout_at(cut, &mut round).await {
                    Ok(_) => (Drained::Finished, deadline),
                    Err(_) => (Drained::CutOff, deadline),
                };
            }
        }
    };
    // The round future is dropped here, if it was cut off: its open transaction is discarded and rolls back.
    r.stop();
    (
        how,
        tokio::time::timeout_at(deadline, r.release_held())
            .await
            .ok(),
    )
}

/// The worker's runners, built once so their lease owners stay the same for the whole process: the release after a
/// cut-off round gives back exactly this worker's jobs.
pub struct Jobs {
    runner: AppRunner,
    dispatcher: Dispatcher,
    crm: CrmSync<adapter_crm::Gate<Arc<Kernel>>>,
    training: Enrolment<adapter_training::Gate<Arc<Kernel>>>,
    stop: Stop,
    kernel: Arc<Kernel>,
    /// When the diagnostics were last purged (once an hour is enough: reports are kept by the hour).
    purged: Mutex<Option<Instant>>,
    quiet: QuietPairs<Arc<Kernel>, Arc<Kernel>>,
    /// When the quiet pairs were last looked for.
    swept: Mutex<Option<Instant>>,
    moments: Moments<Arc<Kernel>, Arc<Kernel>>,
    daily: Daily<Arc<Kernel>, Arc<Kernel>>,
    /// When the daily reports due were last opened.
    reported: Mutex<Option<Instant>>,
    /// When the assessments due were last opened: everyone's, then those of who had just changed.
    assessed: Mutex<(Option<Instant>, Option<Instant>)>,
}

/// How often a worker purges the client diagnostics past their retention.
const PURGE_EVERY: Duration = Duration::from_secs(3600);

/// How often a worker pauses the pairs with no session for a while, and resumes those that have one again: they are counted in days.
const SWEEP_EVERY: Duration = Duration::from_secs(24 * 3600);
/// How often a worker opens the assessments due, and those of the people changed in the last `CHANGED_WITHIN` minutes.
const MOMENTS_EVERY: Duration = Duration::from_secs(3600);
/// How often a worker opens the daily reports due.
const DAILY_EVERY: Duration = Duration::from_secs(300);
const CHANGED_EVERY: Duration = Duration::from_secs(60);
const CHANGED_WITHIN: i64 = 10;

/// Is a purge due at `now`, the last one at `last` (none yet: due)?
fn purge_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.duration_since(t) >= PURGE_EVERY)
}

impl Jobs {
    pub fn new(s: &AppState) -> Result<Self, PortError> {
        let stop = Stop::default();
        let crm = adapter_crm::Gate::new(s.kernel.clone(), crate::providers::crm());
        let training = adapter_training::Gate::new(s.kernel.clone(), crate::providers::training());
        Ok(Self {
            runner: s.runner()?.with_stop(stop.clone()),
            dispatcher: s.dispatcher()?.with_stop(stop.clone()),
            crm: CrmSync::new(s.kernel.clone(), crm).with_stop(stop.clone()),
            training: Enrolment::new(s.kernel.clone(), training).with_stop(stop.clone()),
            stop,
            kernel: s.kernel.clone(),
            purged: Mutex::default(),
            quiet: s.quiet_pairs(),
            swept: Mutex::default(),
            moments: s.moments(),
            daily: s.daily(),
            reported: Mutex::default(),
            assessed: Mutex::default(),
        })
    }
}

impl Jobs {
    /// Purges every tenant's diagnostics and sign-ins past their retention, and the copies no repeat can need, when the
    /// last purge is `PURGE_EVERY` old, one tenant at a time (a failing tenant does not stop the others), and not once a
    /// stop is requested.
    async fn purge(&self, now: Instant) -> Vec<String> {
        if !purge_due(*self.purged.lock().expect("purge clock"), now) {
            return vec![];
        }
        // the clock moves once the tenants are known: a failed listing is tried again at the next round
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![format!("diagnostics: {}", PortError::from(e).reason())],
        };
        *self.purged.lock().expect("purge clock") = Some(now);
        let (mut out, mut sign_ins, mut copies) = (vec![], vec![], vec![]);
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            out.push((t, self.kernel.purge_diagnostics(t).await));
            sign_ins.push((t, self.kernel.purge_sign_ins(t).await));
            copies.push((t, self.kernel.purge_copies(t).await));
        }
        let mut out = failures("diagnostics", out);
        out.extend(failures("sign-ins", sign_ins));
        out.extend(failures("copies", copies));
        out
    }

    /// Pauses and resumes every tenant's quiet pairs, as [`Jobs::purge`] purges: one tenant at
    /// a time, once a day.
    async fn sweep_quiet_pairs(&self, now: Instant) -> Vec<String> {
        let last = *self.swept.lock().expect("sweep clock");
        if last.is_some_and(|t| now.duration_since(t) < SWEEP_EVERY) {
            return vec![];
        }
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![format!("quiet pairs: {}", PortError::from(e).reason())],
        };
        *self.swept.lock().expect("sweep clock") = Some(now);
        let (mut out, mut pairs) = (vec![], vec![]);
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            let swept = self.quiet.sweep(&crate::quiet_ctx(t)).await;
            for (id, why) in swept.iter().flat_map(|s| &s.failed) {
                pairs.push(format!("quiet pairs {t}: pair {id}: {why}"));
            }
            out.push((t, swept));
        }
        pairs.extend(failures("quiet pairs", out));
        pairs
    }

    /// Opens the assessments due today, one tenant at a time: everyone's each hour, so no day passes without a look at
    /// it, and between two of these, each minute, the first one of who was just changed.
    async fn open_moments(&self, now: Instant) -> Vec<String> {
        let clock = || self.assessed.lock().expect("moments clock");
        let last = *clock();
        let Some(look) = look_now(last, now) else {
            return vec![];
        };
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![format!("moments: {}", PortError::from(e).reason())],
        };
        *clock() = looked(last, look, now);
        let (mut out, mut people) = (vec![], vec![]);
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            let opened = self.moments.open(&crate::moments_ctx(t), look).await;
            for (id, why) in opened.iter().flat_map(|o| &o.failed) {
                people.push(format!("moments {t}: person {id}: {why}"));
            }
            out.push((t, opened));
        }
        people.extend(failures("moments", out));
        people
    }

    /// Opens the daily reports due, one tenant at a time, every few minutes.
    async fn open_daily_reports(&self, now: Instant) -> Vec<String> {
        let last = *self.reported.lock().expect("daily clock");
        if last.is_some_and(|t| now.duration_since(t) < DAILY_EVERY) {
            return vec![];
        }
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![format!("site days: {}", PortError::from(e).reason())],
        };
        *self.reported.lock().expect("daily clock") = Some(now);
        let (mut out, mut sites) = (vec![], vec![]);
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            let opened = self.daily.open(&crate::daily_ctx(t)).await;
            for (id, why) in opened.iter().flat_map(|o| &o.failed) {
                sites.push(format!("site days {t}: site {id}: {why}"));
            }
            out.push((t, opened));
        }
        sites.extend(failures("site days", out));
        sites
    }
}

/// Whose assessments to look at `now`: everyone's was last looked at at `all`, those of who had just changed at `changed`.
fn look_now((all, changed): (Option<Instant>, Option<Instant>), now: Instant) -> Option<Look> {
    let due = |last: Option<Instant>, every| last.is_none_or(|t| now.duration_since(t) >= every);
    if due(all, MOMENTS_EVERY) {
        Some(Look::All)
    } else {
        due(changed, CHANGED_EVERY).then_some(Look::Changed(CHANGED_WITHIN))
    }
}

/// The two clocks after `look`: one at who changed does not put off the next one at everyone.
fn looked(
    (all, _): (Option<Instant>, Option<Instant>),
    look: Look,
    now: Instant,
) -> (Option<Instant>, Option<Instant>) {
    (if look == Look::All { Some(now) } else { all }, Some(now))
}

fn failures<T>(what: &str, r: Vec<(TenantId, Result<T, PortError>)>) -> Vec<String> {
    r.into_iter()
        .filter_map(|(t, r)| r.err().map(|e| format!("{what} {t}: {}", e.reason())))
        .collect()
}

impl Rounds for Jobs {
    async fn round(&self) -> Vec<String> {
        let mut out = failures("jobs", self.runner.run_all().await);
        out.extend(failures("outbox", self.dispatcher.dispatch_all().await));
        out.extend(failures("crm", self.crm.run_all().await));
        out.extend(failures("training", self.training.run_all().await));
        out.extend(failures("erase", self.kernel.erase_all(&self.stop).await));
        out.extend(self.purge(Instant::now()).await);
        out.extend(self.sweep_quiet_pairs(Instant::now()).await);
        out.extend(self.open_moments(Instant::now()).await);
        out.extend(self.open_daily_reports(Instant::now()).await);
        out
    }

    fn stop(&self) {
        self.stop.request();
    }

    async fn release_held(&self) -> usize {
        let mut n = 0;
        let jobs = self.runner.release_held().await;
        let outbox = self.dispatcher.release_held().await;
        let crm = self.crm.release_held().await;
        let training = self.training.release_held().await;
        for (what, rs) in [
            ("jobs", jobs),
            ("outbox", outbox),
            ("crm", crm),
            ("training", training),
        ] {
            for (t, r) in rs {
                match r {
                    Ok(k) => n += k,
                    Err(e) => eprintln!("release {what} {t}: {}", e.reason()),
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Instant;

    use super::*;

    /// Everyone's assessments each hour, those of who had just changed each minute in between.
    #[test]
    fn everyone_is_looked_at_each_hour_and_who_changed_each_minute() {
        let t = Instant::now();
        let at = |s: u64| Some(t + Duration::from_secs(s));
        let look = |last, s| look_now(last, t + Duration::from_secs(s));
        assert_eq!(look((None, None), 0), Some(Look::All));
        assert_eq!(look((at(0), at(0)), 59), None);
        assert_eq!(
            look((at(0), at(0)), 60),
            Some(Look::Changed(10)),
            "WHO CHANGED WAITS"
        );
        assert_eq!(look((at(0), at(3540)), 3599), None);
        assert_eq!(
            look((at(0), at(3590)), 3600),
            Some(Look::All),
            "EVERYONE WAITS"
        );
        let (mut clocks, mut seen) = ((None, None), vec![]);
        for minute in 0..=60 {
            let now = t + Duration::from_secs(60 * minute);
            let l = look_now(clocks, now).unwrap();
            clocks = looked(clocks, l, now);
            if l == Look::All {
                seen.push(minute);
            }
        }
        assert_eq!(seen, [0, 60], "WHO CHANGED PUTS EVERYONE OFF");
    }

    /// A round that takes `takes` (forever if `None`) and records what happened, in order.
    struct Fake {
        takes: Option<Duration>,
        /// How long the round waits before it says it started (a slow runner's late start).
        late: Duration,
        /// Told once the round has started: a test that stops a running round waits for it, never for a clock.
        started: Arc<tokio::sync::Notify>,
        /// How long the release takes (forever if `None`).
        release: Option<Duration>,
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    struct Dropped(Arc<Mutex<Vec<&'static str>>>, bool);
    impl Drop for Dropped {
        fn drop(&mut self) {
            if !self.1 {
                self.0.lock().unwrap().push("round dropped unfinished");
            }
        }
    }

    impl Rounds for Fake {
        async fn round(&self) -> Vec<String> {
            tokio::time::sleep(self.late).await;
            self.log.lock().unwrap().push("round started");
            self.started.notify_one();
            let mut guard = Dropped(self.log.clone(), false);
            match self.takes {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending::<()>().await,
            }
            guard.1 = true;
            self.log.lock().unwrap().push("round finished");
            vec![]
        }
        fn stop(&self) {
            self.log.lock().unwrap().push("stop");
        }
        async fn release_held(&self) -> usize {
            self.log.lock().unwrap().push("release");
            match self.release {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending::<()>().await,
            }
            0
        }
    }

    fn fake(takes: Option<Duration>) -> Fake {
        Fake {
            takes,
            late: Duration::ZERO,
            started: Arc::default(),
            release: Some(Duration::ZERO),
            log: Arc::default(),
        }
    }

    /// Shutdown signal `after` from now.
    async fn signal(after: Duration) {
        tokio::time::sleep(after).await;
    }

    /// Shutdown signal once the fake's round has started: a timer raced the round's own start on a slow runner
    /// (queue run 53214529194, 2 Jan: the stop came before the round).
    async fn once_started(started: Arc<tokio::sync::Notify>) {
        started.notified().await;
    }

    #[tokio::test]
    async fn a_signal_between_rounds_stops_at_once_and_releases() {
        let f = fake(Some(Duration::ZERO));
        let t = Instant::now();
        let (how, _) = run(
            &f,
            Duration::from_secs(3600),
            Duration::from_secs(30),
            signal(Duration::from_millis(20)),
        )
        .await;
        assert_eq!(how, Drained::Idle);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert_eq!(*f.log.lock().unwrap(), ["stop", "release"]);
    }

    #[tokio::test]
    async fn a_round_in_progress_is_told_to_stop_and_finishes_within_the_grace() {
        // The round starts late, as on a slow runner; the signal waits for it.
        let mut f = fake(Some(Duration::from_millis(300)));
        f.late = Duration::from_millis(100);
        let (how, _) = run(
            &f,
            Duration::ZERO,
            Duration::from_secs(30),
            once_started(f.started.clone()),
        )
        .await;
        assert_eq!(how, Drained::Finished);
        assert_eq!(
            *f.log.lock().unwrap(),
            ["round started", "stop", "round finished", "stop", "release"],
            "the stop must reach the round while it runs, and the release come after it"
        );
    }

    #[tokio::test]
    async fn a_round_past_the_grace_is_cut_off_then_its_jobs_released() {
        let mut f = fake(None);
        f.late = Duration::from_millis(100);
        let t = Instant::now();
        let (how, _) = run(
            &f,
            Duration::ZERO,
            Duration::from_millis(200),
            once_started(f.started.clone()),
        )
        .await;
        assert_eq!(how, Drained::CutOff);
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "the grace period bounds the drain: {:?}",
            t.elapsed()
        );
        assert_eq!(
            *f.log.lock().unwrap(),
            [
                "round started",
                "stop",
                "round dropped unfinished",
                "stop",
                "release"
            ],
            "the cut-off round must be gone (rolled back) before its jobs are released"
        );
    }

    #[tokio::test]
    async fn the_whole_drain_release_included_ends_within_the_grace() {
        // A round that never ends, then a release that never ends: both are cut at the one deadline.
        // The signal comes once the round has started: on a timer, a stalled runner saw it before the first round
        // and drained Idle (rev8 #842).
        let mut f = fake(None);
        f.release = None;
        f.late = Duration::from_millis(100);
        let grace = Duration::from_millis(400);
        let t = Instant::now();
        let (how, released) = run(&f, Duration::ZERO, grace, once_started(f.started.clone())).await;
        let took = t.elapsed();
        assert_eq!(
            (how, released),
            (Drained::CutOff, None),
            "the never-ending round and release must both be cut off"
        );
        assert!(
            took < f.late + grace + Duration::from_millis(300),
            "the drain outlived the grace: {took:?}"
        );
        assert!(
            took >= f.late + grace - Duration::from_millis(20),
            "the release was not given what is left of the grace: {took:?}"
        );
    }

    #[test]
    fn the_grace_is_bounded() {
        assert_eq!(parse_grace(None), Ok(DEFAULT_GRACE));
        assert_eq!(parse_grace(Some("2")), Ok(Duration::from_secs(2)));
        assert_eq!(parse_grace(Some("120")), Ok(Duration::from_secs(120)));
        for bad in ["0", "1", "121", "86400", "-5", "1.5", ""] {
            assert!(parse_grace(Some(bad)).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn the_diagnostics_are_purged_on_the_first_round_then_once_an_hour() {
        let t = Instant::now();
        assert!(purge_due(None, t), "DIAGNOSTICS: PURGED ON THE FIRST ROUND");
        assert!(
            !purge_due(Some(t), t + Duration::from_secs(3599)),
            "DIAGNOSTICS: PURGED EVERY ROUND"
        );
        assert!(
            purge_due(Some(t), t + PURGE_EVERY),
            "DIAGNOSTICS: PURGED ONCE AN HOUR"
        );
    }

    /// The worker starts listening before the role check and first waits later: a stop sent in between still counts.
    #[tokio::test]
    async fn a_stop_sent_before_anyone_waits_is_kept() {
        use tokio::signal::unix::{SignalKind, signal};
        // Seen here first: proof that the signal has arrived (and it no longer ends the test process).
        let mut seen = signal(SignalKind::terminate()).unwrap();
        let stop = stop_signal().unwrap();
        let sent = std::process::Command::new("kill")
            .args(["-TERM", &std::process::id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        seen.recv().await;
        let kept = tokio::time::timeout(Duration::from_secs(5), stop).await;
        assert!(kept.is_ok(), "A STOP SENT BEFORE ANYONE WAITED IS LOST");
    }
}
