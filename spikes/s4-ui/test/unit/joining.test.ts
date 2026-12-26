// k-signup-screen part A: who opens the app (runtime joining.ts). A person the server knows as nobody in the agency
// gets the sign-up form, or its waiting page while their request is open; a member never does, whatever the server
// answers them; and the sign-up read is spent only on a person who is nobody there.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { heldAt, newcomerPage, visitorOf } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';
import { compileScreen, validateBundle } from '@s4/compiler';

const ID = '0b6f3c1e-5d2a-4c8e-9f1a-2e3d4c5b6a70';
const TERMS = 'https://example.test/terms';
const DECL = { role: 'newcomer', page: 'page.join', waiting: 'page.join_waiting' };
type Answer = { status: number; body?: unknown };
// a fake server: one answer per path, every call recorded with its headers
function server(answers: Record<string, Answer | (() => never)>) {
  const calls: { url: string; headers: Record<string, string> }[] = [];
  const f = async (url: string, init: { headers: Record<string, string> }) => {
    calls.push({ url, headers: init.headers });
    const a = answers[url];
    if (typeof a === 'function') a();
    const { status, body } = (a ?? { status: 404 }) as Answer;
    return { ok: status < 300, json: async () => (body === undefined ? Promise.reject(new Error('no body')) : body) };
  };
  return { f, calls };
}
const INBOX = '/v1/inbox?unread=true';
const SIGNUP = '/v1/sign-up';
const refused = (code: string): Answer => ({ status: 403, body: { code } });

test('a member opens the app: the sign-up read is not spent', async () => {
  const s = server({ [INBOX]: { status: 200, body: { rows: [] } } });
  assert.deepEqual(await visitorOf('', 'tok', ID, s.f), { kind: 'member' });
  assert.deepEqual(s.calls.map((c) => c.url), [INBOX], 'A MEMBER NEVER ASKS FOR THE SIGN-UP');
});

test('a member the server refuses something else (no access, an outage) is still a member, never the form', async () => {
  for (const a of [refused('access.denied'), { status: 500, body: { code: 'internal' } }, { status: 502 }]) {
    const s = server({ [INBOX]: a, [SIGNUP]: { status: 200, body: { terms_version: 'v1', open_request: null } } });
    assert.deepEqual(await visitorOf('', 'tok', ID, s.f), { kind: 'member' }, `A MEMBER REFUSED ELSEWHERE IS STILL A MEMBER: ${JSON.stringify(a)}`);
    assert.deepEqual(s.calls.map((c) => c.url), [INBOX], `ONLY NOBODY ASKS FOR THE SIGN-UP: ${JSON.stringify(a)}`);
  }
  const down = server({ [INBOX]: () => { throw new Error('offline'); } });
  assert.deepEqual(await visitorOf('', 'tok', ID, down.f), { kind: 'member' });
});

test('a person who is nobody there gets the terms to consent to, and the form', async () => {
  for (const code of ['identity.not_member', 'identity.unknown_account']) {
    const s = server({ [INBOX]: refused(code), [SIGNUP]: { status: 200, body: { terms_version: 'v3', terms_url: TERMS, open_request: null } } });
    const v = await visitorOf('', 'tok', ID, s.f);
    assert.deepEqual(v, { kind: 'newcomer', terms: 'v3', termsUrl: TERMS, filed: null }, `NOBODY GETS THE FORM: ${code}`);
    assert.deepEqual(newcomerPage(DECL, v as any), { page: 'page.join', args: { terms_version: 'v3', terms_url: TERMS } }, 'THE FORM CARRIES THE TERMS AND THEIR TEXT');
    assert.deepEqual(s.calls.map((c) => c.url), [INBOX, SIGNUP]);
  }
});

test('terms not published yet (no address): the form opens and says so (kmob #147)', async () => {
  const s = server({ [INBOX]: refused('identity.not_member'), [SIGNUP]: { status: 200, body: { terms_version: 'v3', terms_url: null, open_request: null } } });
  const v = await visitorOf('', 'tok', ID, s.f);
  assert.deepEqual(newcomerPage(DECL, v as any), { page: 'page.join', args: { terms_version: 'v3', terms_url: '' } });
});

test('a person whose request is open gets the waiting page, on every visit', async () => {
  const s = server({ [INBOX]: refused('identity.not_member'), [SIGNUP]: { status: 200, body: { terms_version: 'v3', open_request: '7d1e0a52-3f4b-4c6d-8e9f-0a1b2c3d4e5f' } } });
  const v = await visitorOf('', 'tok', ID, s.f);
  assert.deepEqual(newcomerPage(DECL, v as any), { page: 'page.join_waiting', args: {} }, 'AN OPEN REQUEST WAITS');
});

test('an agency that takes no sign-ups: the app as before, the server\'s own refusal', async () => {
  for (const a of [refused('identity.not_member'), refused('identity.already_linked'), { status: 200, body: { terms_version: '' } }, { status: 200, body: {} }]) {
    const s = server({ [INBOX]: refused('identity.not_member'), [SIGNUP]: a });
    assert.deepEqual(await visitorOf('', 'tok', ID, s.f), { kind: 'member' }, `NO FORM THAT CANNOT BE SENT: ${JSON.stringify(a)}`);
  }
});

test('both reads carry the sign-in and name the agency; none without its id', async () => {
  const s = server({ [INBOX]: refused('identity.not_member'), [SIGNUP]: { status: 200, body: { terms_version: 'v1', open_request: null } } });
  await visitorOf('', 'tok', ID, s.f);
  for (const c of s.calls) assert.deepEqual(c.headers, { authorization: 'Bearer tok', 'x-tenant': ID }, c.url);
  const bare = server({ [INBOX]: { status: 200, body: {} } });
  await visitorOf('', 'tok', undefined, bare.f);
  assert.deepEqual(bare.calls[0].headers, { authorization: 'Bearer tok' });
});

test('the tenant file\'s sign-up names a role of its own, two pages that exist, on the records API', () => {
  const T = 'oakridge-tutoring';
  const codes = (m: (f: any) => void) => validateBundle(bundleFor(T, m).bundle).filter((e) => e.code === 'ui.sign_up.invalid').map((e) => `${e.params.what}=${e.params.value}`);
  assert.deepEqual(codes(() => {}), [], 'the fixture is valid');
  assert.deepEqual(codes((f) => (f.tenant.sign_up.role = 'tutor', f.tenant.role_sets = f.tenant.role_sets.filter((r: string[]) => r[0] !== 'tutor'))), ['role_set=tutor'], 'THE SIGN-UP ROLE IS A ROLE SET OF ITS OWN');
  assert.deepEqual(codes((f) => (f.tenant.sign_up.role = 'visitor')), ['role=visitor', 'role_set=visitor'], 'THE SIGN-UP ROLE IS THE TENANT\'S');
  assert.deepEqual(codes((f) => (f.tenant.sign_up.waiting = 'page.nowhere')), ['page=page.nowhere'], 'THE SIGN-UP PAGES EXIST');
  assert.deepEqual(codes((f) => (f.tenant.api = 'mock')), ['api=mock'], 'ONLY THE RECORDS API SIGNS UP');
});

test('the form leads to the waiting page, for the sign-up role only', () => {
  const { bundle } = bundleFor('oakridge-tutoring');
  const form = (roles: string[]) => {
    const d: any = compileScreen(bundle, { roles, size: 'expanded', client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: 'page.signup' }).doc;
    const found: any[] = [];
    const walk = (n: any) => (n?.block === 'route-form@3' && found.push(n), (n?.children ?? []).forEach(walk));
    walk(d.root);
    return found[0];
  };
  assert.deepEqual(form(['applicant'])?.props.on_success, { route: 'page.signup_waiting' }, 'THE FILED FORM OPENS THE WAITING PAGE');
  // a page with nothing access-controlled is no link for anyone else: a member's tree has no such form at all
  assert.equal(form(['tutor']), undefined);
});

test('a newcomer is held on their one page; a member never stays on a sign-up page (rev6 kmob #142)', () => {
  const home = 'page.home';
  const fresh = { kind: 'newcomer', terms: 'v3', termsUrl: TERMS, filed: null } as const;
  const at = (page: string, args: Record<string, string> = {}) => ({ page, args });
  // the form: from any other address, Back included
  assert.deepEqual(heldAt(DECL, fresh, at('page.sessions'), false, home), at('page.join', { terms_version: 'v3', terms_url: TERMS }), 'BACK LEADS TO THE FORM');
  assert.equal(heldAt(DECL, fresh, at('page.join', { terms_version: 'v3', terms_url: TERMS }), false, home), null, 'on the form: stays');
  // rev6 kmob #174: the form's own address with other terms than the server's (a stale reload, a crafted link) leads
  // to the server's terms
  for (const args of [{ terms_version: 'v2', terms_url: TERMS }, { terms_version: 'v3', terms_url: 'https://elsewhere.test/other' }, {}] as Record<string, string>[])
    assert.deepEqual(heldAt(DECL, fresh, at('page.join', args), false, home), at('page.join', { terms_version: 'v3', terms_url: TERMS }), `THE TERMS ARE THE SERVER'S: ${JSON.stringify(args)}`);
  const unpublished = { kind: 'newcomer', terms: 'v3', termsUrl: '', filed: null } as const;
  assert.deepEqual(heldAt(DECL, unpublished, at('page.join', { terms_version: 'v3', terms_url: TERMS }), false, home), at('page.join', { terms_version: 'v3', terms_url: '' }), 'NO LINK OPENS AN UNPUBLISHED FORM');
  // filed in this tab: the waiting page, and the form is no longer theirs
  assert.deepEqual(heldAt(DECL, fresh, at('page.join', { terms_version: 'v3', terms_url: TERMS }), true, home), at('page.join_waiting'), 'A FILED REQUEST NEVER SHOWS THE FORM AGAIN');
  assert.equal(heldAt(DECL, fresh, at('page.join_waiting'), true, home), null);
  const waiting = { kind: 'newcomer', terms: 'v3', termsUrl: TERMS, filed: 'r1' } as const;
  assert.deepEqual(heldAt(DECL, waiting, at('page.sessions'), false, home), at('page.join_waiting'), 'an open request: the waiting page');
  // a member: staff accepted them, so the home page; any other address is theirs
  const member = { kind: 'member' } as const;
  for (const p of ['page.join', 'page.join_waiting']) assert.deepEqual(heldAt(DECL, member, at(p), false, home), at(home), `AN ACCEPTED PERSON GOES HOME: ${p}`);
  assert.equal(heldAt(DECL, member, at('page.sessions'), false, home), null);
});

test('a member read that hangs is a member\'s, the app as before', async () => {
  const never = async () => new Promise<never>(() => {});
  let timer: ReturnType<typeof setTimeout> | undefined;
  const hung = new Promise((ok) => (timer = setTimeout(() => ok('still waiting'), 2000)));
  const got = await Promise.race([visitorOf('', 'tok', ID, never as any, 50), hung]);
  clearTimeout(timer);
  assert.deepEqual(got, { kind: 'member' }, 'A HANGING READ IS A MEMBER\'S');
});
