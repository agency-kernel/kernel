// k-client-diagnostics part 2: the apps' reporter (runtime `diagnostics`). What a report holds, at most MAX_REPORTS a
// page load, each distinct report once, nothing without a sink, and a sink that fails is let go.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  codeOf,
  keptReports,
  listenForCrashes,
  MAX_REPORTS,
  reportCall,
  reportCrash,
  resetReports,
  routeOf,
  setReportPage,
  setReportSink,
  type DiagnosticReport,
} from '@s4/runtime';

const APP = { client: 'web', app_version: '1.4.0', platform: 'web' } as const;
function sink(page = 'page.sessions', fail = false) {
  const sent: DiagnosticReport[] = [];
  resetReports();
  setReportSink({ send: async (r) => (sent.push(r), fail ? Promise.reject(new Error('offline')) : true), app: APP, page: () => page });
  return sent;
}

test('a crash names the app, the page as a pattern, the message and the stack', () => {
  const sent = sink('page.signup_waiting');
  const e = new Error('boom');
  reportCrash(e);
  assert.deepEqual(sent, [{ ...APP, kind: 'crash', route: 'page.signup-waiting', message: 'boom', stack: e.stack }], 'DIAGNOSTICS: A CRASH REPORT');
});

test('a call names the provider code and the step', () => {
  const sent = sink();
  reportCall(Object.assign(new Error('could not connect'), { reasonName: 'NotAllowed' }), 'join');
  assert.deepEqual(sent, [{ ...APP, kind: 'call', route: 'page.sessions', call_code: 'notallowed', call_step: 'join', message: 'could not connect' }]);
});

test('each distinct report once, at most MAX_REPORTS a page load', () => {
  const sent = sink();
  reportCrash(new Error('same'));
  reportCrash(new Error('same'));
  assert.equal(sent.length, 1, 'DIAGNOSTICS: THE SAME CRASH IS SENT ONCE');
  for (let i = 0; i < MAX_REPORTS + 3; i++) reportCrash(new Error(`crash ${i}`));
  assert.equal(sent.length, MAX_REPORTS, 'DIAGNOSTICS: NO MORE THAN MAX_REPORTS A PAGE LOAD');
});

test('nothing is sent without a sink, and a sink that fails throws nothing', async () => {
  resetReports();
  setReportSink(null);
  reportCrash(new Error('nowhere'));
  const sent = sink('page.x', true);
  reportCrash(new Error('offline'));
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(sent.length, 1);
});

test('codes and routes the server takes, or none', () => {
  assert.equal(codeOf({ code: 'Join Refused!' }), 'join-refused-');
  assert.equal(codeOf({ code: 401 }), '401');
  assert.equal(codeOf(undefined), 'unknown');
  assert.equal(routeOf('page.Call'), 'page.call');
  assert.equal(routeOf('page with spaces'), undefined);
  assert.equal(routeOf(undefined), undefined);
});

test("the window's uncaught errors and rejections are reported until stopped", () => {
  const sent = sink();
  const t = new EventTarget();
  const stop = listenForCrashes(t as any);
  t.dispatchEvent(Object.assign(new Event('error'), { error: new Error('thrown') }));
  t.dispatchEvent(Object.assign(new Event('unhandledrejection'), { reason: new Error('rejected') }));
  stop();
  t.dispatchEvent(Object.assign(new Event('error'), { error: new Error('after') }));
  assert.deepEqual(
    sent.map((r) => r.message),
    ['thrown', 'rejected'],
    'DIAGNOSTICS: THE WINDOW IS LISTENED TO',
  );
  setReportSink(null);
});

// The phone app on a device (native/src/shell/crashes.ts): React Native's global handler reports, and the handler
// that was there before still runs; stopping puts it back.
test("on a device, React Native's global handler reports and still calls the handler before it", async () => {
  const { catchCrashes } = await import('../../native/src/shell/crashes.ts');
  const sent = sink();
  const before: unknown[] = [];
  let handler = (e: unknown, _fatal?: boolean) => void before.push(e);
  const g = globalThis as { ErrorUtils?: unknown };
  g.ErrorUtils = { getGlobalHandler: () => handler, setGlobalHandler: (h: typeof handler) => void (handler = h) };
  try {
    const first = handler;
    const stop = catchCrashes();
    const e = new Error('on a device');
    handler(e, true);
    assert.deepEqual(
      sent.map((r) => r.message),
      ['on a device'],
      'DIAGNOSTICS: A DEVICE CRASH IS NOT REPORTED',
    );
    assert.deepEqual(before, [e], "DIAGNOSTICS: THE DEVICE'S OWN HANDLER NO LONGER RUNS");
    stop();
    assert.equal(handler, first, 'stopping puts the handler before back');
  } finally {
    delete g.ErrorUtils;
    setReportSink(null);
  }
});

// rev6 kmob #448 FYI: the app's entry starts reporting before it reads anything, and the shell's effect asks again;
// what reports starts once, and the effect's end (a remount) leaves the entry's on (runtime `startedOnce`, used by both
// crashes.ts and crashes.web.ts).
test('started by the entry and by the shell, reporting starts once and stays until the last one stops', async () => {
  const { startedOnce } = await import('@s4/runtime');
  let starts = 0;
  let stops = 0;
  const ask = startedOnce(() => (starts++, () => void stops++));
  const entry = ask();
  const shell = ask();
  assert.equal(starts, 1, 'DIAGNOSTICS: A SECOND START STARTS REPORTING AGAIN');
  shell();
  shell();
  assert.equal(stops, 0, "DIAGNOSTICS: THE SHELL'S STOP ENDS THE ENTRY'S REPORTING");
  entry();
  assert.equal(stops, 1, 'the last stop stops it');
  const again = ask();
  assert.equal(starts, 2, 'asked again after the last stop, it starts again');
  again();
});

test('a sign-out stops the reports: none leaves with the API of who signed out', async () => {
  const { signOut } = await import('@s4/runtime/host');
  const sent = sink();
  signOut({ sessionStorage: { removeItem: () => undefined }, location: { pathname: '/', assign: () => undefined } });
  reportCrash(new Error('after the sign-out'));
  assert.deepEqual(sent, [], 'DIAGNOSTICS: A REPORT LEAVES AFTER THE SIGN-OUT');
});

test('what breaks before the first sink is sent with it, at most MAX_REPORTS, with no page before one is drawn', () => {
  resetReports();
  for (let i = 0; i < MAX_REPORTS + 2; i++) reportCrash(new Error(`starting ${i % (MAX_REPORTS + 1)}`));
  const kept = keptReports();
  const sent = [] as DiagnosticReport[];
  setReportSink({ send: async (r) => sent.push(r), app: APP, page: () => 'page.sessions' });
  assert.deepEqual(
    sent.map((r) => [r.kind, r.message, r.route]),
    Array.from({ length: MAX_REPORTS }, (_, i) => ['crash', `starting ${i}`, undefined]),
    'DIAGNOSTICS: A CRASH BEFORE THE FIRST SINK IS LOST',
  );
  assert.deepEqual(sent[0].client, 'web', 'DIAGNOSTICS: A KEPT CRASH HAS NO APP');
  assert.match((sent[0] as { stack?: string }).stack ?? '', /starting 0/, 'DIAGNOSTICS: A KEPT CRASH HAS NO STACK');
  assert.equal(kept, MAX_REPORTS, 'DIAGNOSTICS: A CRASH LOOP BEFORE THE FIRST SINK KEEPS WITHOUT BOUND');
});

test('a crash on the first page, before the sink, names that page', () => {
  resetReports();
  let page: string | undefined = 'page.sessions';
  setReportPage(() => page);
  reportCrash(new Error('the first page breaks'));
  page = 'page.home';
  const sent = [] as DiagnosticReport[];
  setReportSink({ send: async (r) => sent.push(r), app: APP, page: () => page });
  assert.deepEqual(
    sent.map((r) => [r.message, r.route]),
    [['the first page breaks', 'page.sessions']],
    'DIAGNOSTICS: A CRASH ON THE FIRST PAGE NAMES NO PAGE',
  );
  resetReports();
  reportCrash(new Error('after a reset'));
  setReportSink({ send: async (r) => sent.push(r), app: APP, page: () => undefined });
  assert.equal(sent.at(-1)?.route, undefined, 'DIAGNOSTICS: A RESET KEEPS THE PAGE OF THE PAGE LOAD BEFORE');
});

test('none as the first call keeps nothing for the next sink', () => {
  resetReports();
  setReportSink(null);
  reportCrash(new Error('nowhere'));
  const sent = [] as DiagnosticReport[];
  setReportSink({ send: async (r) => sent.push(r), app: APP, page: () => 'page.x' });
  assert.deepEqual(sent, [], 'DIAGNOSTICS: A CRASH AFTER A FIRST NONE IS KEPT');
});

test('after a sign-out nothing is kept for the next sink', () => {
  const first = sink();
  setReportSink(null);
  reportCrash(new Error('signed out'));
  const next = [] as DiagnosticReport[];
  setReportSink({ send: async (r) => next.push(r), app: APP, page: () => 'page.x' });
  assert.deepEqual([first, next], [[], []], "DIAGNOSTICS: A CRASH AFTER A SIGN-OUT LEAVES WITH THE NEXT PERSON'S API");
});

test('a crash repeated while the app starts is kept once, and leaves room for the others', () => {
  resetReports();
  for (let i = 0; i < 10; i++) reportCrash(new Error('loop'));
  reportCrash(new Error('other'));
  const sent = [] as DiagnosticReport[];
  setReportSink({ send: async (r) => sent.push(r), app: APP, page: () => 'page.x' });
  assert.deepEqual(
    sent.map((r) => r.message),
    ['loop', 'other'],
    'DIAGNOSTICS: A REPEATED START-UP CRASH CROWDS OUT THE OTHERS',
  );
});
