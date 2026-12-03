// The shell's toast stack (lane KB item 1): which toasts are shown and for how long, how a command result becomes a
// toast, the catalogue cases, the strings reaching the document, and tokens-only styles.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { compileScreen, compileTheme, loadTenant } from '@s4/compiler';
import { isKnown } from '@s4/runtime';
import { TOAST_MAX, TOAST_MS, TOAST_TONES, dismissToast, pushToast, toastAssertive, toastLifetime, toastOfResult, toastTone, type Toast } from '../../web/src/shell/toasts.ts';
import { bundleFor, core } from './helpers.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const t = (id: number, tone: Toast['tone'], text = `t${id}`): Toast => ({ id, text, tone });
const ids = (l: Toast[]) => l.map((x) => x.id);

test('the toast tones are tone-registry names; anything else reads as info', () => {
  for (const n of TOAST_TONES) assert.ok(isKnown('tone', n), n);
  assert.equal(toastTone('danger'), 'danger');
  assert.equal(toastTone('warning'), 'info');
  assert.equal(toastTone(undefined), 'info');
  assert.equal(toastTone('__proto__'), 'info');
});

test('a success or info toast closes after 5 s; a refusal stays and is announced assertively', () => {
  assert.equal(TOAST_MS, 5000);
  assert.equal(toastLifetime('success'), 5000);
  assert.equal(toastLifetime('info'), 5000);
  assert.equal(toastLifetime('danger'), null);
  assert.equal(toastAssertive('danger'), true);
  assert.equal(toastAssertive('success'), false);
  assert.equal(toastAssertive('info'), false);
});

test('at most three are shown: the oldest self-closing toast goes first, a waiting refusal is kept', () => {
  assert.equal(TOAST_MAX, 3);
  let l: Toast[] = [];
  for (let i = 1; i <= 5; i++) l = pushToast(l, t(i, 'success'));
  assert.deepEqual(ids(l), [3, 4, 5], 'successes only: the newest three');
  l = pushToast([t(1, 'danger'), t(2, 'success'), t(3, 'success')], t(4, 'info'));
  assert.deepEqual(ids(l), [1, 3, 4], 'the refusal outlives an older success');
  l = pushToast([t(1, 'danger'), t(2, 'danger'), t(3, 'danger')], t(4, 'danger'));
  assert.deepEqual(ids(l), [2, 3, 4], 'all refusals: the oldest goes');
  l = pushToast([t(1, 'danger'), t(2, 'danger'), t(3, 'danger')], t(4, 'success'));
  assert.deepEqual(ids(l), [2, 3, 4], 'the newest is always shown');
  assert.equal(pushToast([], t(1, 'success')).length, 1);
});

test('closing removes only that toast', () => {
  const l = [t(1, 'danger'), t(2, 'success')];
  assert.deepEqual(ids(dismissToast(l, 1)), [2]);
  assert.deepEqual(ids(dismissToast(l, 9)), [1, 2]);
  assert.equal(l.length, 2, 'the list is not changed in place');
});

test('a command result: the shell\'s done text is a success, any other text a refusal', () => {
  assert.deepEqual(toastOfResult('Done', 'Done'), { text: 'Done', tone: 'success' });
  assert.deepEqual(toastOfResult('You cannot do this (x).', 'Done'), { text: 'You cannot do this (x).', tone: 'danger' });
  assert.equal(toastOfResult('Done', undefined).tone, 'danger', 'no done text in the document: never read as a success');
});

test('every toast catalogue case gives the stack it shows', () => {
  const cases = parse(readFileSync(join(SPIKE, 'web/src/shell/examples.yaml'), 'utf8')).cases;
  assert.ok(cases.length >= 4);
  for (const c of cases) {
    let l: Toast[] = [];
    c.push.forEach((p: { text: string; tone: string }, i: number) => (l = pushToast(l, { id: i + 1, text: p.text, tone: toastTone(p.tone) })));
    assert.deepEqual(l.map((x) => x.text), c.shown, c.id);
  }
});

test('the close label reaches every document, in each locale', () => {
  const web = core.clients.find((c) => c.id === 'web-1')!;
  const { bundle, errors } = bundleFor('northwind-care', () => {});
  assert.deepEqual(errors, []);
  for (const [locale, text] of [['en', 'Close'], ['fr', 'Fermer']] as const) {
    const doc: any = compileScreen(bundle, { roles: ['carer'], size: 'expanded', client: web, locale, route: 'page.home' }).doc;
    assert.equal(doc.strings['shell.toast.close'], text, locale);
  }
});

test('the toast styles read only declared tokens (no raw colour, no fallback)', () => {
  const theme = compileTheme(core.tokens, core.resolver, { set: {} }, 'light', 'comfortable', loadTenant('oakridge-tutoring').packTheme);
  const declared = new Set(Object.keys(theme).map((k) => `--${k.replace(/\./g, '-')}`));
  const css = readFileSync(join(SPIKE, 'web/src/shell/toasts.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  const bad: string[] = [];
  for (const m of css.matchAll(/var\((--[a-zA-Z0-9-]+)\s*(,)?/g)) {
    if (!declared.has(m[1])) bad.push(`unknown ${m[1]}`);
    if (m[2]) bad.push(`fallback on ${m[1]}`);
  }
  for (const m of css.matchAll(/#[0-9a-fA-F]{3,8}\b|\b(rgb|rgba|hsl|hsla|oklch)\(/g)) bad.push(`raw colour ${m[0]}`);
  assert.deepEqual(bad, []);
});
