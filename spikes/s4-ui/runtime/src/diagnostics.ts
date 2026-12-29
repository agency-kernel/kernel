// k-client-diagnostics part 2: what the apps send when they break, to our own server only (`POST /v1/diagnostics`,
// kernel `diagnostics`, which scrubs it and keeps it without the person). A report holds the error's message and
// stack, the app (web or native, its version, its platform) and the page's name; for a call, the provider's code and
// the step that failed. Never a record, a field value or who is signed in.
// At most MAX_REPORTS a page load, each distinct report once, never retried: a crash in a loop sends a few, and a
// report that cannot be sent is let go. Nothing is sent until the app has an API to send through (`setReportSink`):
// what breaks before it (the app starting, the first screen) is kept, at most MAX_REPORTS, with the page being drawn
// if there is one yet (`setReportPage`), and sent when the first sink comes. Once a sink was set, none (a sign-out) keeps nothing: no report of one person's page
// leaves with the next one's API.

export type AppInfo = { client: 'web' | 'native'; app_version: string; platform: string };
export type DiagnosticReport = AppInfo & { route?: string; message: string } & (
    | { kind: 'crash'; stack?: string }
    | { kind: 'call'; call_code: string; call_step: string }
  );
export type ReportSink = { send: (r: DiagnosticReport) => Promise<unknown>; app: AppInfo; page: () => string | undefined };

export const MAX_REPORTS = 5;
/** What the server takes as a code or a step, and as a screen's pattern (kernel `diagnostics`). */
const CODE = /^[a-z0-9._-]{1,60}$/;
const ROUTE = /^[a-z0-9._/:{}-]{1,100}$/;

let sink: ReportSink | null = null;
let count = 0;
const seen = new Set<string>();
/** Before any sink was set: the reports of the app starting, each without its app, sent with the first. */
let early: { r: Omit<DiagnosticReport, keyof AppInfo>; key: string }[] | null = [];
/** The page the app is drawing, known before its sink (a block that breaks on the first page names it). */
let drawing: (() => string | undefined) | null = null;

/** Names the page the app is drawing (none: no page), read when a report is made before the app has a sink. */
export function setReportPage(page: (() => string | undefined) | null) {
  drawing = page;
}

/** Sets where reports go (none: nowhere); the count and the reports already sent stay for the page's life. The
 *  first call sends what was kept before it, if it is a sink, or lets it go. */
export function setReportSink(s: ReportSink | null) {
  sink = s;
  const kept = early ?? [];
  early = null;
  if (s) for (const k of kept) send({ ...s.app, ...k.r } as DiagnosticReport, k.key);
}

/** For tests: forgets the count, the reports already sent and those kept, as at a page load. */
export function resetReports() {
  count = 0;
  seen.clear();
  sink = null;
  early = [];
  drawing = null;
}

/** For tests: how many reports of the app starting are kept (a crash in a loop keeps no more than MAX_REPORTS). */
export const keptReports = () => early?.length ?? 0;

/** Keeps a report of the app starting, until the first sink (at most MAX_REPORTS, each once). */
function keep(r: Omit<DiagnosticReport, keyof AppInfo>, key: string) {
  if (early && early.length < MAX_REPORTS && !early.some((k) => k.key === key)) early.push({ r, key });
}

/** The page's name as a screen pattern the server takes (`page.signup_waiting` -> `page.signup-waiting`); none when
 * it is not one. */
export function routeOf(page: string | undefined): string | undefined {
  const r = page?.toLowerCase().replace(/_/g, '-');
  return r && ROUTE.test(r) ? r : undefined;
}

/** A provider's error as a code the server takes: its `reasonName`, `code` or name, lower case; `unknown` when none. */
export function codeOf(e: unknown): string {
  const o = (e ?? {}) as Record<string, unknown>;
  const raw = [o.reasonName, o.code, o.name].find((v) => (typeof v === 'string' && v) || typeof v === 'number');
  const c = String(raw ?? '')
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, '-')
    .slice(0, 60);
  return CODE.test(c) ? c : 'unknown';
}

const textOf = (e: unknown) => (e instanceof Error ? e.message : typeof e === 'string' ? e : String((e as any)?.message ?? e)).trim() || 'unknown';

function send(r: DiagnosticReport, key: string) {
  if (!sink || count >= MAX_REPORTS || seen.has(key)) return;
  count++;
  seen.add(key);
  void sink.send(r).catch(() => undefined);
}

/** A crash: an error nobody caught (a render, a handler, a promise). */
export function reportCrash(e: unknown) {
  const message = textOf(e);
  const stack = e instanceof Error && e.stack ? e.stack : undefined;
  if (!sink) return keep({ kind: 'crash', route: routeOf(drawing?.()), message, ...(stack ? { stack } : {}) }, `crash ${message}`);
  send({ ...sink.app, kind: 'crash', route: routeOf(sink.page()), message, ...(stack ? { stack } : {}) }, `crash ${message}`);
}

/** A call that failed at `step` (`join`, `rejoin`) with the provider's error `e`. */
export function reportCall(e: unknown, step: string) {
  if (!sink) return;
  const call_code = codeOf(e);
  send({ ...sink.app, kind: 'call', route: routeOf(sink.page()), call_code, call_step: step, message: textOf(e) }, `call ${step} ${call_code}`);
}

/** `start` once however many ask: the app's entry asks before it reads anything, its shell's effect again; the
 *  function returned stops it once the last one that asked is done (a remount leaves the entry's on). */
export function startedOnce(start: () => () => void): () => () => void {
  let users = 0;
  let stop: (() => void) | null = null;
  return () => {
    users++;
    stop ??= start();
    let done = false;
    return () => {
      if (done) return;
      done = true;
      if (--users > 0) return;
      stop?.();
      stop = null;
    };
  };
}

/** Reports what a window (the web app, the phone app in a browser) does not catch; the returned function stops. */
export function listenForCrashes(w: Pick<Window, 'addEventListener' | 'removeEventListener'>): () => void {
  const onError = (ev: Event) => reportCrash((ev as ErrorEvent).error ?? (ev as ErrorEvent).message);
  const onRejection = (ev: Event) => reportCrash((ev as PromiseRejectionEvent).reason);
  w.addEventListener('error', onError);
  w.addEventListener('unhandledrejection', onRejection);
  return () => {
    w.removeEventListener('error', onError);
    w.removeEventListener('unhandledrejection', onRejection);
  };
}
