// ADR 036: the client's side of popups. It asks at its three moments only, shows one at a time, waits for unsaved
// input and open dialogs, and never lets a blocking one go but by the button that ends it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { createPopupFlow, createRecordsApi, holdPopups, popupAnswerOf, popupsFree, type MarkAnswer, type Popup, type PopupState } from '@s4/runtime';
import { flowOf } from '../../runtime/src/popups-hook.ts';
import { popupButtons, popupError } from '../../web/src/blocks/popup/logic.ts';
import { compileScreen } from '@s4/compiler';
import type { ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx } from './native-render.ts';

const popup = (id: string, over: Partial<Popup> = {}): Popup => ({ id, revision: 1, as: 'dialog', blocking: false, title: id, text: null, actions: [], snooze: false, ...over });
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

/** A server answering `at` with its list of popups, one per ask, minus the ones closed (never a blocking one). */
function world(answers: Record<string, Popup[]>, o: { banners?: Popup[]; mark?: (id: string, m: string) => MarkAnswer } = {}) {
  const asked: string[] = [];
  const marks: string[] = [];
  const went: string[] = [];
  let state: PopupState = { popup: null, banners: [], error: null };
  const done = new Set<string>();
  const flow = createPopupFlow({
    ask: async (at, seen) => {
      asked.push(seen.length ? `${at} seen=${seen}` : at);
      return { popup: (answers[at] ?? []).find((p) => !done.has(p.id) && (p.blocking || !seen.includes(p.id))) ?? null, banners: o.banners ?? [] };
    },
    mark: async (id, revision, m) => {
      marks.push(`${m} ${id}@${revision}`);
      const r = o.mark?.(id, m) ?? { ok: true as const };
      if (r.ok && m === 'done') done.add(id);
      return r;
    },
    free: popupsFree,
    go: (r) => went.push(r),
    changed: (s) => (state = s),
  });
  return { flow, asked, marks, went, now: () => state };
}

test('one at a time: the next is asked for after the first is closed, naming it, then the page is asked', async () => {
  const w = world({ sign_in: [popup('a'), popup('b')], 'page:page.x': [popup('b'), popup('c')] });
  w.flow.start('page.x');
  await settle();
  assert.equal(w.now().popup?.id, 'a');
  assert.deepEqual(w.asked, ['sign_in'], 'POPUP ONE AT A TIME');
  await w.flow.act(w.now().popup!, { close: true });
  await settle();
  assert.equal(w.now().popup?.id, 'b');
  await w.flow.act(w.now().popup!, { close: true });
  await settle();
  assert.equal(w.now().popup?.id, 'c', 'b was closed a moment ago: the page does not bring it back');
  assert.deepEqual(w.asked, ['sign_in', 'sign_in seen=a', 'sign_in seen=a,b', 'page:page.x seen=a,b']);
  assert.deepEqual(w.marks, ['shown a@1', 'close a@1', 'shown b@1', 'close b@1', 'shown c@1']);
});

test('it waits while a form has unsaved input', async () => {
  const w = world({ sign_in: [popup('a')] });
  const release = holdPopups();
  w.flow.start('page.x');
  await settle();
  assert.deepEqual([w.asked, w.now().popup], [[], null], 'POPUP OVER UNSAVED INPUT');
  release();
  await settle();
  assert.equal(w.now().popup?.id, 'a');
});

test('input started while the server is asked: the answer waits for it too', async () => {
  let answer = (_: Popup) => {};
  let state: PopupState = { popup: null, banners: [], error: null };
  const flow = createPopupFlow({
    ask: (at) => (at === 'sign_in' ? new Promise((r) => (answer = (p) => r({ popup: p, banners: [] }))) : Promise.resolve({ popup: null, banners: [] })),
    mark: async () => ({ ok: true }),
    free: popupsFree,
    go() {},
    changed: (s) => (state = s),
  });
  flow.start('page.x');
  await settle();
  const release = holdPopups();
  answer(popup('a'));
  await settle();
  const held = state.popup;
  release();
  await settle();
  assert.equal(held, null, 'POPUP OVER INPUT STARTED MEANWHILE');
  assert.equal(state.popup?.id, 'a', 'shown once the input is saved or left');
});

/** The records API over a server that answers `reply`, and what it was sent. */
async function served(reply: { status: number; body: unknown }, run: (api: ReturnType<typeof createRecordsApi>, sent: string[]) => Promise<void>) {
  const sent: string[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: any, init: any = {}) => {
    sent.push(`${init.method ?? 'GET'} ${url}${init.body ? ` ${init.body}` : ''}`);
    return new Response(JSON.stringify(reply.body), { status: reply.status, headers: { 'content-type': 'application/json' } });
  }) as typeof fetch;
  const { bundle } = bundleFor('oakridge-tutoring');
  try {
    await run(createRecordsApi(bundle.files.tenant, ['manager'], 'http://kernel.test', 't', { locale: 'fr' }), sent);
  } finally {
    globalThis.fetch = real;
  }
}

test('the calls: the moment, platform, language and what was closed; a mark names its popup and revision', async () => {
  await served({ status: 200, body: { popup: null, banners: [] } }, async (api, sent) => {
    await api.popupsNow('page:page.x', 'web', []);
    await api.popupsNow('after:visit.close', 'ios', ['a', 'b']);
    assert.deepEqual(await api.markPopup('a/b', 3, 'snooze'), { ok: true });
    assert.deepEqual(sent, [
      'GET http://kernel.test/v1/popups/now?at=page%3Apage.x&platform=web&locale=fr',
      'GET http://kernel.test/v1/popups/now?at=after%3Avisit.close&platform=ios&locale=fr&seen=a%2Cb',
      'POST http://kernel.test/v1/popups/a%2Fb/snooze {"revision":3}',
    ]);
  });
  await served({ status: 409, body: { code: 'record.stale', params: {} } }, async (api) => {
    assert.deepEqual(await api.popupsNow('sign_in', 'web', []), { popup: null, banners: [] }, 'a refused read is none');
    const r = await api.markPopup('a', 1, 'done');
    assert.equal(!r.ok && r.error.code, 'record.stale');
  });
});

test('only a command that was done is told: no preview, no refusal, nothing after it stops', async () => {
  const told: string[] = [];
  const write = (api: ReturnType<typeof createRecordsApi>, dryRun?: boolean) => api.command('learner.create', {}, { first_name: 'Ada' }, { dryRun });
  await served({ status: 200, body: { id: '1', record: { id: '1' } } }, async (api) => {
    const stop = api.onWritten((c) => told.push(c));
    assert.ok((await write(api, true)).ok);
    assert.deepEqual(told, [], 'POPUP AFTER A PREVIEW');
    assert.ok((await write(api)).ok);
    assert.deepEqual(told, ['learner.create']);
    stop();
    assert.ok((await write(api)).ok);
    assert.equal(told.length, 1, 'told after it stopped');
  });
  await served({ status: 422, body: { code: 'field.required', params: {} } }, async (api) => {
    api.onWritten((c) => told.push(c));
    assert.equal((await write(api)).ok, false);
    assert.equal(told.length, 1, 'POPUP AFTER A REFUSED COMMAND');
  });
});

test('without the flag in the navigation there is no flow and no request', async () => {
  await served({ status: 200, body: { popup: null, banners: [] } }, async (api, sent) => {
    const ctx = (popups?: boolean) => ({ api, doc: { route: 'page.x', page: 'page.x', nav: { popups } }, navigate() {} }) as any;
    const view = { draw() {}, go() {}, overlays: popupsFree };
    for (const flag of [undefined, false]) {
      const off = flowOf(ctx(flag), 'web');
      off?.attach(view);
      await settle();
      assert.deepEqual([off, sent], [null, []], 'POPUPS OFF ASK');
    }
    const on = flowOf(ctx(true), 'web')!;
    on.attach(view);
    for (let i = 0; i < 200 && sent.length < 2; i++) await new Promise((r) => setImmediate(r));
    on.stop();
    assert.deepEqual(sent.map((u) => new URL(u.slice(4)).searchParams.get('at')), ['sign_in', 'page:page.x']);
  });
});

test('a newcomer (k-signup-screen) asks for no popup, even where the navigation turns them on', async () => {
  await served({ status: 200, body: { popup: null, banners: [] } }, async (api, sent) => {
    const ctx = { api, newcomer: true, doc: { route: 'page.x', page: 'page.x', nav: { popups: true } }, navigate() {} } as any;
    const flow = flowOf(ctx, 'web');
    flow?.attach({ draw() {}, go() {}, overlays: popupsFree });
    await settle();
    flow?.stop();
    assert.deepEqual([flow, sent], [null, []], 'A NEWCOMER ASKS FOR THE AGENCY\'S POPUPS');
  });
});

test('a blocking popup: no close, stays on another page, ends when the server took the answer', async () => {
  let refuse = true;
  const rules = popup('rules', { blocking: true, actions: [{ acknowledge: true, label: 'I agree' }] });
  const w = world({ sign_in: [rules] }, { mark: (_, m) => (m === 'done' && refuse ? { ok: false, error: { code: 'internal.error', params: {} } } : { ok: true }) });
  w.flow.start('page.x');
  await settle();
  await w.flow.act(rules, { close: true });
  w.flow.page('page.y');
  await settle();
  assert.equal(w.now().popup?.id, 'rules', 'POPUP BLOCKING STAYS');
  await w.flow.act(rules, { acknowledge: true });
  assert.equal(w.now().popup?.id, 'rules', 'POPUP REFUSED ANSWER STAYS');
  assert.equal(popupError(rules, w.now().error, { 'shell.popup.failed': 'Try again' }), 'Try again');
  refuse = false;
  await w.flow.act(rules, { acknowledge: true });
  await settle();
  assert.equal(w.now().popup, null);
  assert.ok(!w.marks.includes('close rules@1'));
});

test('a blocking popup never covers the page its own button leads to', async () => {
  const p = popup('todo', { blocking: true, actions: [{ route: 'page.todo', label: 'Go' }] });
  const w = world({ sign_in: [p], 'page:page.x': [p] });
  w.flow.start('page.x');
  await settle();
  await w.flow.act(w.now().popup!, p.actions[0]);
  assert.deepEqual(w.went, ['page.todo']);
  w.flow.page('page.todo');
  await settle();
  assert.equal(w.now().popup, null);
  const on = world({ sign_in: [p] });
  on.flow.start('page.todo');
  await settle();
  assert.equal(on.now().popup, null, 'POPUP COVERS ITS OWN PAGE');
});

test('leaving the page drops its popup; an answer for the page left is not shown', async () => {
  const w = world({ 'page:page.x': [popup('x')], 'page:page.y': [popup('y')] });
  w.flow.start('page.x');
  await settle();
  assert.equal(w.now().popup?.id, 'x');
  w.flow.page('page.y');
  await settle();
  assert.equal(w.now().popup?.id, 'y', 'POPUP OF THE PAGE LEFT');
  w.flow.page('page.x');
  w.flow.page('page.z');
  await settle();
  assert.equal(w.now().popup, null);
});

test('after a command, before the page it leads to; nothing is asked without a moment', async () => {
  const w = world({ 'after:visit.close': [popup('thanks')] });
  w.flow.start('page.x');
  await settle();
  w.asked.length = 0;
  w.flow.after('visit.close');
  w.flow.page('page.y');
  await settle();
  assert.equal(w.now().popup?.id, 'thanks', 'POPUP AFTER A COMMAND');
  await w.flow.act(w.now().popup!, { close: true });
  await settle();
  assert.deepEqual(w.asked, ['after:visit.close', 'after:visit.close seen=thanks', 'page:page.y seen=thanks']);
});

test('a failed read or a server that keeps answering never holds the person', async () => {
  let n = 0;
  let state: PopupState | null = null;
  const flow = createPopupFlow({ ask: async () => ({ popup: popup(`p${n++}`), banners: [] }), mark: async () => ({ ok: true }), free: popupsFree, go() {}, changed: (s) => (state = s) });
  flow.start('page.x');
  for (let i = 0; i < 30; i++) {
    await settle();
    if (state!.popup) await flow.act(state!.popup, { close: true });
  }
  assert.equal(n, 10, 'POPUPS IN A ROW');
  assert.equal(state!.popup, null);
  const down = createPopupFlow({ ask: () => Promise.reject(new Error('down')), mark: async () => ({ ok: true }), free: popupsFree, go() {}, changed: (s) => (state = s) });
  down.start('page.x');
  await settle();
  assert.deepEqual(state, { popup: null, banners: [], error: null });
});

test('a closed banner stays closed on the next page', async () => {
  const w = world({}, {});
  const b = popup('b', { as: 'banner' });
  let first = true;
  let state: PopupState = { popup: null, banners: [], error: null };
  const flow = createPopupFlow({ ask: async () => ({ popup: null, banners: first ? ((first = false), [b]) : [] }), mark: async () => ({ ok: true }), free: popupsFree, go() {}, changed: (s) => (state = s) });
  flow.start('page.x');
  await settle();
  assert.deepEqual(state.banners.map((x) => x.id), ['b']);
  await flow.act(b, { close: true });
  flow.page('page.y');
  await settle();
  assert.deepEqual(state.banners, [], 'POPUP BANNER BACK');
  assert.equal(w.asked.length, 0);
});

test('texts take their values, numbers in the reader\'s language; markup stays text', () => {
  const a = popupAnswerOf({ popup: { id: 'a', revision: 2, as: 'poster', blocking: false, title: '{open} open', text: 'Hello {name}', params: { open: 1200, name: '<b>Ada</b>' }, actions: [], snooze: false }, banners: [] }, 'fr');
  assert.match(a.popup!.title, /^1\s200 open$/);
  assert.equal(a.popup!.text, 'Hello <b>Ada</b>');
  assert.equal(a.popup!.as, 'dialog', 'a shape this build does not know is a dialog');
  assert.deepEqual(popupAnswerOf(null, 'en'), { popup: null, banners: [] });
});

test('buttons: one main, "later" when declared, always a way to close, none of these on a blocking one', () => {
  const s = { 'shell.popup.close': 'Close', 'shell.popup.snooze': 'Later' };
  const p = popup('a', { actions: [{ route: 'page.y', label: 'Go' }], snooze: true });
  assert.deepEqual(popupButtons(p, s).map((b) => [b.label, b.primary]), [['Go', true], ['Later', false], ['Close', false]]);
  assert.deepEqual(popupButtons({ ...p, blocking: true }, s).map((b) => b.label), ['Go'], 'POPUP BLOCKING BUTTONS');
});

test('the navigation turns them on for every client; without it nothing is asked', () => {
  for (const on of [true, undefined]) {
    const b = bundleFor('northwind-care', (f: any) => void Object.assign(f.navigation, { popups: on, sign_out: {} }));
    assert.deepEqual(b.errors, []);
    for (const client of core.clients) {
      const d = compileScreen(b.bundle, { roles: [b.bundle.files.tenant.roles[0]], size: 'large', client, locale: b.bundle.files.tenant.locales[0], route: Object.keys(b.bundle.pages)[0] }).doc as ScreenDoc;
      if (d.kind === 'screen') assert.equal(d.nav.popups, on, `POPUPS IN THE ${client.id} DOCUMENT`);
    }
  }
});

test('an app that shows popups declares its sign-out', () => {
  const { errors } = bundleFor('northwind-care', (f: any) => (delete f.navigation.sign_out, void (f.navigation.popups = true)));
  assert.deepEqual(errors.map((e) => e.code), ['ui.nav.popups_need_sign_out'], 'POPUPS WITHOUT A SIGN-OUT');
});

test('native: a system modal the back button closes, unless it is blocking', async () => {
  const { SHEET } = await import('../../native/src/drawer-sheet.ts');
  const { PopupView } = await import('../../web/src/blocks/popup/native.tsx');
  const { ThemeCtx } = await import('../../native/src/registry.tsx');
  const was = SHEET.Modal;
  let modal: any;
  SHEET.Modal = ((m: any) => ((modal = m), h('div', null, m.children))) as any;
  try {
    for (const blocking of [false, true]) {
      const did: unknown[] = [];
      const p = popup('rules', { blocking, actions: [{ acknowledge: true, label: 'I agree' }] });
      const markup = html(h(ThemeCtx.Provider, { value: { 'color.overlay.scrim': 'rgb(16 24 40 / 0.45)' } }, h(PopupView, { p, error: null, strings: recordsCtx().doc.strings, act: (_: Popup, what: unknown) => did.push(what), signOut() {} })));
      assert.match(markup, /role="dialog"/);
      // React Native drops the `rgb(r g b / a)` form
      assert.match(markup, /background-color:\s*rgba\(16,\s*24,\s*40,\s*0\.45\d*\)/, 'the page behind is dimmed');
      assert.equal(/shell\.sign_out/.test(markup), blocking, 'signing out stays possible under a blocking one');
      modal.onRequestClose();
      assert.deepEqual(did, blocking ? [] : [{ close: true }], 'POPUP NATIVE BACK');
    }
  } finally {
    SHEET.Modal = was;
  }
});

test('every block a person types in holds popups back, or says why it need not', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const root = new URL('../../', import.meta.url);
  const search = 'a search, a filter or a page number: nothing to lose';
  const field = 'a field of a form: the form holds';
  const free: Record<string, string> = {
    'web/src/pager.tsx': search,
    'web/src/shell/search.tsx': search,
    'web/src/directory-block.tsx': search,
    'web/src/calendar-block.tsx': search,
    'web/src/blocks/filter-panel/web.tsx': search,
    'web/src/blocks/filter-panel/native.tsx': search,
    'native/src/blocks/records/table.tsx': search,
    'web/src/blocks/picker/lookup.tsx': field,
    'web/src/multi-picker.tsx': field,
    'web/src/inputs/minutes.tsx': field,
    'web/src/inputs/decimal.tsx': field,
    'web/src/inputs/zone.tsx': field,
    'web/src/inputs/yes-no.tsx': field,
    'web/src/inputs/scaled.tsx': field,
    'native/src/blocks/records/inputs.tsx': field,
    'web/src/registry.tsx': 'the form over sample data: popups are asked for on the records API only',
    'web/src/blocks/import/web.tsx': 'a dialog of its own: popups wait for it',
    'web/src/shell/help-body.tsx': 'in the help panel, a dialog of its own: popups wait for it',
    'web/src/blocks/video-call/controls.tsx': 'each choice is applied at once',
  };
  const typed: string[] = [];
  for (const dir of ['web/src/', 'native/src/'])
    for (const f of readdirSync(new URL(dir, root), { recursive: true }) as string[])
      if (f.endsWith('.tsx') && /<(TextInput|input|textarea|select)\b/.test(readFileSync(new URL(dir + f, root), 'utf8'))) typed.push(dir + f);
  const bare = typed.filter((f) => !/\buseHoldPopups\(/.test(readFileSync(new URL(f, root), 'utf8')));
  assert.deepEqual(bare.sort(), Object.keys(free).sort(), 'POPUP OVER TYPED INPUT');
});
