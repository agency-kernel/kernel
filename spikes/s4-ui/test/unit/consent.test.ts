// route-form@3 `consent` (kmob #147, rev6 kmob #142 MUST 1): the sign-up form names the terms the person accepts and
// links their text; the version is sent only once they tick it, and an agency that published no text gets no form
// that posts. Shared by the web and the phone form (runtime consentOf/consentForm); the browser half is
// test/e2e/sign-up.spec.ts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, loadCalls } from '@s4/compiler';
import { consentForm, consentOf } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const TERMS = 'https://example.test/terms';
const decl = () => loadCalls()['signups.request'] as any;
const C = { input: 'terms_version', version: 'params.terms_version', url: 'params.terms_url' };
const scope = (terms_version: string, terms_url: string) => ({ params: { terms_version, terms_url } });
const typed = { name: 'Sam', account_type: 'parent' };

test('the version is sent only once the person ticks the consent, and the consent is never laid out', () => {
  const c = consentOf(C, scope('v3', TERMS));
  assert.deepEqual(c, { input: 'terms_version', readable: true, version: 'v3', url: TERMS });
  const before = consentForm(decl(), ['name', 'account_type', 'track', 'message'], typed, {}, c, false);
  assert.equal('terms_version' in before.body, false, 'AN UNTICKED CONSENT IS NEVER SENT');
  assert.equal(before.ready, false);
  assert.equal(before.shown.some((i) => i.name === 'terms_version'), false, 'the consent is no field to type');
  const after = consentForm(decl(), ['name', 'account_type', 'track', 'message'], typed, {}, c, true);
  assert.equal(after.body.terms_version, 'v3', 'A TICKED CONSENT SENDS THE VERSION SHOWN');
  assert.equal(after.ready, true);
});

test('no version or no https address of the text: the consent is closed and the form never ready', () => {
  for (const [v, u, why] of [
    ['v3', '', 'no address'],
    ['', TERMS, 'no version'],
    ['v3', 'http://example.test/terms', 'not https'],
    ['v3', 'javascript:alert(1)', 'another scheme'],
  ]) {
    const c = consentOf(C, scope(v, u));
    assert.deepEqual(c, { input: 'terms_version', readable: false }, `A CONSENT TO NO READABLE TEXT IS CLOSED: ${why}`);
    const f = consentForm(decl(), undefined, typed, {}, c, true);
    assert.equal('terms_version' in f.body, false, why);
    assert.equal(f.ready, false, why);
  }
});

const TENANT = 'oakridge-tutoring';
const web = core.clients.find((c) => c.id === 'web-1')!;
const form = (client = web) => {
  const d: any = compileScreen(bundleFor(TENANT).bundle, { roles: ['applicant'], size: 'expanded', client, locale: 'en', route: 'page.signup' }).doc;
  const found: any[] = [];
  const walk = (n: any) => (n?.id === 'form' && found.push(n), (n?.children ?? []).forEach(walk));
  walk(d.root);
  return found[0];
};

test('the sign-up form carries the consent, its texts resolved', () => {
  const f = form();
  assert.equal(f.block, 'route-form@3');
  assert.equal(f.props.consent.label, 'I accept the terms of Oakridge Tutoring (version {version})');
  assert.match(f.props.consent.unpublished, /not open yet/);
  assert.equal(f.props.values, undefined, 'the version is no fixed value: it waits for the tick');
});

test('a client without route-form@3 gets the update notice, never a form posting a consent it never showed', () => {
  const old = { ...web, id: 'web-old', blocks: web.blocks.filter((b: string) => b !== 'route-form@3') };
  assert.equal(form(old as any)?.block, 'notice@1', 'ROUTE-FORM@3 HAS NO DOWNGRADE');
});

test('a consent names an input of the call, neither laid out nor fixed, read from declared parameters', () => {
  const codes = (mutate: (c: any, props: any, page: any) => void) =>
    bundleFor(TENANT, (f) => {
      const page = f.pages['page.signup'];
      const props = page.layout.children.find((n: any) => n.id === 'form').props;
      mutate(props.consent, props, page);
    }).errors.map((e: any) => `${e.code}:${e.params.input ?? e.params.field}`);
  assert.deepEqual(codes(() => undefined), [], 'the fixture validates');
  assert.ok(codes((c) => (c.input = 'colour')).includes('ui.call.unknown_input:colour'), 'AN UNKNOWN CONSENT INPUT IS REFUSED');
  assert.ok(codes((_, p) => p.inputs.push('terms_version')).includes('ui.call.fixed_input_laid_out:terms_version'), 'A LAID-OUT CONSENT IS REFUSED');
  assert.ok(codes((_, p) => (p.values = { terms_version: "'v1'" })).includes('ui.call.fixed_input_laid_out:terms_version'), 'a fixed consent is refused');
  assert.ok(codes((_, __, page) => delete page.params.terms_url).includes('ui.form.value_unknown_param:terms_version'), 'A CONSENT READS DECLARED PARAMETERS');
});
