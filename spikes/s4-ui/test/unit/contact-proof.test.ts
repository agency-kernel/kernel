// contact-proof@1 (k-contact-verify-screen): the reader proves a contact of their own record with a code. Its example is
// a valid node; the validator takes only a query of one record and a contact the entity proves, read with its proof;
// the compiler gives the block that proof's column; the records API posts the two kernel routes and hands back their
// refusals; the native block draws each step.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { compileScreen, walkDoc } from '@s4/compiler';
import { createRecordsApi } from '@s4/runtime';
import { BLOCK_PROPS, Node } from '@s4/schema';
import { checkable, codeOf, holdsPopups, ownOf, provedOf, RESEND_SECONDS, waitOf } from '../../web/src/blocks/contact-proof/logic.ts';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { ContactProofView } = await import('../../web/src/blocks/contact-proof/native.tsx');
const TENANT = 'oakridge-tutoring';
const QUERY = 'q.individual.mine';
const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/contact-proof/examples.yaml'), 'utf8')).cases;
const node = () => structuredClone(cases[0].node);
/** The platform's English strings, as a document carries them. */
const EN: Record<string, string> = parse(readFileSync(join(import.meta.dirname, '..', '..', 'fixtures/core/i18n.en.yaml'), 'utf8'));
/** A page of the example over the reader's own record (`self=true`), for coordinators. */
const withProof = (change: (n: any, files: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    f.tenant.queries[QUERY] = {
      entity: 'individual',
      kind: 'one',
      fields: ['id', 'email', 'email_proven_at', 'phone', 'first_name'],
      params: { id: 'string' },
      args: { self: 'true' },
    };
    f.cedar.roles.coordinator.queries = [...f.cedar.roles.coordinator.queries, QUERY];
    const n = node();
    change(n, f);
    f.pages['page.me'] = { format: 'ui/1', id: 'page.me', route: '/me', title: 'Me', layout: { type: 'stack', id: 'root', children: [n] } };
  });
const sent = (bundle: any, client = 'web-1') => {
  const doc: any = compileScreen(bundle, {
    roles: ['coordinator'],
    size: 'large',
    client: core.clients.find((c) => c.id === client)!,
    locale: 'en',
    route: 'page.me',
  }).doc;
  let props: any = null;
  walkDoc(doc.root, (n: any) => void (n.block === 'contact-proof@1' && (props = n.props)));
  return props;
};

test('contact proof: the example is a valid node, its props closed', () => {
  assert.ok(Node.safeParse(node()).success);
  const ok = (over: object) => BLOCK_PROPS['contact-proof@1'].safeParse({ ...node().props, ...over }).success;
  assert.ok(ok({}));
  assert.equal(ok({ field: undefined }), false, 'CONTACT: A FIELD');
  assert.equal(ok({ field: 'Email!' }), false, 'CONTACT: A FIELD NAME');
  assert.equal(ok({ proven: 'first_name' }), false, "CONTACT: THE PROOF COLUMN IS THE COMPILER'S, NEVER THE PAGE'S");
  assert.equal(ok({ query: undefined }), false, 'CONTACT: A QUERY');
});

test('contact proof: one record, a contact its entity proves, read with its proof', () => {
  assert.deepEqual(withProof().errors, []);
  const codes = (change: (n: any, f: any) => void) => withProof(change).errors.map((e) => `${e.code}:${e.params.field ?? e.params.kind}`);
  assert.deepEqual(
    codes((n) => (n.props.field = 'first_name')),
    ['ui.contact.not_provable:first_name'],
    'CONTACT: NOT A CONTACT THE ENTITY PROVES',
  );
  assert.deepEqual(
    codes((n) => (n.props.field = 'phone')),
    ['ui.query.missing_field:phone_proven_at'],
    'CONTACT: ITS PROOF IS READ',
  );
  assert.ok(codes((_, f) => (f.tenant.queries[QUERY].kind = 'list')).includes('ui.query.wrong_kind:one'), 'CONTACT: ONE RECORD');
});

test('contact proof: sent with its proof column to the apps that draw it, never without its query', () => {
  for (const c of ['web-1', 'native-1.4']) assert.equal(sent(withProof().bundle, c)?.proven, 'email_proven_at', `CONTACT: SENT TO ${c} WITH ITS PROOF`);
  const denied = withProof((_, f) => (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== QUERY)));
  assert.equal(sent(denied.bundle), null, 'CONTACT: NOT WITHOUT ITS QUERY');
});

test('contact proof: proved, to prove, or nothing to prove; the wait a refusal asks; a code as typed', () => {
  assert.equal(provedOf({ email: 'a@example.test', email_proven_at: '2026-12-01T10:00:00Z' }, 'email', 'email_proven_at'), 'proved');
  assert.equal(provedOf({ email: 'a@example.test', email_proven_at: null }, 'email', 'email_proven_at'), 'unproved');
  assert.equal(provedOf({ email: 'a@example.test', email_proven_at: '2026-12-01' }, 'email', undefined), 'unproved', 'CONTACT: NO PROOF COLUMN, NEVER PROVED');
  assert.equal(provedOf({ email: '', email_proven_at: '2026-12-01' }, 'email', 'email_proven_at'), 'none');
  assert.equal(provedOf(undefined, 'email', 'email_proven_at'), 'none');
  assert.equal(waitOf({ code: 'edge.rate_limited', params: { retry_after: '42' } }), 42, "CONTACT: THE EDGE'S WAIT");
  assert.equal(waitOf({ code: 'edge.rate_limited', params: {} }), RESEND_SECONDS);
  assert.equal(waitOf({ code: 'identity.code_limit', params: {} }), RESEND_SECONDS);
  assert.equal(waitOf({ code: 'identity.code_invalid', params: {} }), 0, 'CONTACT: A WRONG CODE ASKS NO WAIT');
  assert.equal(waitOf(null), 0);
  assert.ok(ownOf({ can: { 'individual.self_update': true } }, 'individual'));
  assert.ok(!ownOf({ can: { 'individual.update': true, 'individual.self_update': false } }, 'individual'), 'CONTACT: AN EDITOR IS NOT THE PERSON');
  assert.ok(!ownOf({ can: { 'individual.self_update': true } }, undefined) && !ownOf(undefined, 'individual'));
  assert.equal(codeOf(' 123 456 '), '123456');
  assert.ok(checkable('123-456'));
  assert.ok(!checkable('12a456') && !checkable('12') && !checkable(''), 'CONTACT: DIGITS ONLY');
});

test("contact proof: the records API posts the kernel's two routes and hands back their refusals", async () => {
  const calls: { url: string; method?: string; body?: unknown }[] = [];
  const answers: Response[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    calls.push({ url, method: init?.method, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    return answers.shift()!;
  }) as typeof fetch;
  try {
    const api = createRecordsApi({ queries: {}, commands: [], cedar: { roles: {} } } as any, ['coordinator'], 'http://api.test', 't');
    answers.push(new Response('{}'));
    assert.deepEqual(await api.sendContactCode('individual', 'p/1', 'email'), { ok: true });
    answers.push(new Response(JSON.stringify({ code: 'edge.rate_limited', params: { retry_after: 30, scope: 'ip' } }), { status: 429 }));
    assert.deepEqual(await api.sendContactCode('individual', 'p1', 'email'), {
      ok: false,
      error: { code: 'edge.rate_limited', params: { retry_after: '30', scope: 'ip' } },
    });
    answers.push(new Response(JSON.stringify({ code: 'identity.code_invalid', params: {} }), { status: 422 }));
    assert.deepEqual(await api.checkContactCode('individual', 'p1', 'email', '123456'), { ok: false, error: { code: 'identity.code_invalid', params: {} } });
    assert.deepEqual(
      calls,
      [
        { url: 'http://api.test/v1/records/individual/p%2F1/contact-code', method: 'POST', body: { field: 'email' } },
        { url: 'http://api.test/v1/records/individual/p1/contact-code', method: 'POST', body: { field: 'email' } },
        { url: 'http://api.test/v1/records/individual/p1/contact-code/check', method: 'POST', body: { field: 'email', code: '123456' } },
      ],
      'CONTACT: ONE POST EACH, NEVER RETRIED',
    );
  } finally {
    globalThis.fetch = real;
  }
});

test('contact proof, native: each step, its refusal and its wait', () => {
  const meta: any = {
    entity: 'individual',
    label: 'Person',
    fields: [{ name: 'email', type: 'string', nullable: true, required: false, label: 'Email', rules: {}, options: [] }],
  };
  const n = { ...node(), props: { ...node().props, proven: 'email_proven_at' } };
  const proof = (over: object = {}) => ({ step: 'start', busy: false, error: null, wait: 0, code: '', setCode() {}, send() {}, check() {}, ...over }) as any;
  const draw = (row: object | null, p = proof(), data: object = {}) =>
    textOf(
      html(
        h(ContactProofView, {
          node: n,
          ctx: recordsCtx({ s: (k: string, f?: string) => EN[k] ?? f ?? k, api: { kind: 'records', queries: { [QUERY]: { entity: 'individual' } } } }),
          meta,
          proof: p,
          data: {
            res: { rows: row ? [{ id: 'p1', can: { 'individual.self_update': true }, ...row }] : [], can: {} },
            loading: false,
            error: null,
            ...data,
          } as any,
        }),
      ),
    );
  const me = { email: 'tia@example.test', email_proven_at: null };
  const start = draw(me);
  for (const t of ['Check your Email', 'tia@example.test', 'Not checked', 'Send a code']) assert.ok(start.includes(t), `CONTACT NATIVE: ${t} in ${start}`);
  const proved = draw({ ...me, email_proven_at: '2026-12-01T10:00:00Z' });
  assert.ok(proved.includes('Checked') && !proved.includes('Send a code'), `CONTACT NATIVE: A PROVED CONTACT ASKS NOTHING in ${proved}`);
  const sentNow = draw(me, proof({ step: 'sent', wait: 12 }));
  for (const t of ['A code was sent to tia@example.test', 'Code', 'Check', 'New code in 12 s'])
    assert.ok(sentNow.includes(t), `CONTACT NATIVE: ${t} in ${sentNow}`);
  assert.ok(draw(me, proof({ step: 'sent' })).includes('Send a new code'), 'CONTACT NATIVE: A NEW CODE ONCE THE WAIT IS OVER');
  const limited = draw(me, proof({ error: { code: 'edge.rate_limited', params: { retry_after: '30' } }, wait: 30 }));
  assert.ok(limited.includes('Too many requests: try again in 30 seconds'), `CONTACT NATIVE: THE LIMIT AND ITS WAIT, IN WORDS in ${limited}`);
  const bad = draw(me, proof({ error: { code: 'identity.code_address_invalid', params: {} } }));
  assert.ok(bad.includes('It stays saved, not checked.'), `CONTACT NATIVE: AN ADDRESS NO CODE GOES TO STAYS SAVED in ${bad}`);
  const theirs = draw({ ...me, can: { 'individual.update': true } });
  assert.ok(theirs.includes('Not checked') && !theirs.includes('Send a code'), `CONTACT NATIVE: NOTHING OFFERED ON ANOTHER'S RECORD in ${theirs}`);
  assert.ok(draw(null).includes('Nothing to check yet'), 'CONTACT NATIVE: NO RECORD');
  assert.ok(draw({ email: null, email_proven_at: null }).includes('Nothing to check yet'), 'CONTACT NATIVE: NO CONTACT');
  assert.ok(
    draw(null, proof(), { error: { code: 'network.unreachable', params: {} } }).includes('The server cannot be reached. Try again.'),
    'CONTACT NATIVE: A FAILED READ, IN WORDS',
  );
});

test('a code being typed, or a check on its way, holds popups back (ADR 036)', () => {
  assert.equal(holdsPopups('', false), false, 'an empty box holds nothing');
  assert.equal(holdsPopups(' - ', false), false, 'only spaces and dashes: nothing to lose');
  assert.equal(holdsPopups('12', false), true, 'A POPUP OPENS OVER A CODE BEING TYPED');
  assert.equal(holdsPopups('', true), true, 'A POPUP OPENS WHILE A CODE IS CHECKED');
});
