// A text the agency keeps short (a pupil's surname): the form says how many letters stay for the modes it holds, asks
// for the whole text once the record is no longer shortened, and never cuts what the user types (the server does).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { shortenHint, type FieldMeta } from '@s4/runtime';
import { html, recordsCtx, textOf } from './native-render.ts';

const { FormView } = await import('../../native/src/blocks/records/form.tsx');

const rule = { when: { kind: 'learner' }, by: 'modes', values: ['in_person'], letters: 2, mixed: false, with: ['first_name'] };
const field = (shorten: unknown) => ({ name: 'last_name', type: 'text', nullable: false, required: true, label: 'Surname', rules: {}, options: [], shorten }) as unknown as FieldMeta;
const key = (values: Record<string, unknown>, stored?: Record<string, unknown>, over = {}) => shortenHint(field({ ...rule, ...over }), values, stored)?.key ?? null;
const pupil = (modes: string[], last_name = 'Durand') => ({ kind: 'learner', modes, last_name });

test('the letters kept are said for the modes that shorten, as the settings say', () => {
  assert.equal(key(pupil(['in_person'])), 'form.shortened');
  assert.equal(shortenHint(field({ ...rule, letters: 4 }), pupil(['in_person']))?.params.letters, '4');
  assert.equal(key(pupil(['remote'])), null);
  assert.equal(key(pupil([])), null, 'no mode yet: the server asks for one');
  assert.equal(key({ ...pupil(['in_person']), kind: 'tutor' }), null, 'pupils only');
  assert.equal(key(pupil(['in_person', 'remote'])), null, 'in both modes the surname is whole by default');
  assert.equal(key(pupil(['in_person', 'remote']), undefined, { mixed: true }), 'form.shortened');
  assert.equal(key({ mode: 'in_person' }, undefined, { when: {}, by: 'mode' }), 'form.shortened', 'one mode, not a list');
  assert.equal(shortenHint(field(null), pupil(['in_person'])), null, 'the setting is off');
});

test('a create that leaves the mode empty is read with its default, as the server does; an edit is not', () => {
  const one = { when: {}, by: 'mode', by_default: 'in_person' };
  assert.equal(key({ last_name: 'Durand' }, undefined, one), 'form.shortened', 'THE DEFAULT MODE shortens');
  assert.equal(key({ mode: 'remote' }, undefined, one), null, 'a chosen mode wins over the default');
  assert.equal(key({ last_name: 'Durand' }, undefined, { ...one, by_default: null }), null, 'no default: nothing is known yet');
  assert.equal(key({ last_name: 'Durand' }, undefined, { ...one, by_default: 'remote' }), null);
  const kept = { mode: 'remote', last_name: 'Durand' };
  assert.equal(shortenHint(field({ ...rule, ...one }), kept, undefined, new Set(['mode']))?.key, 'form.shortened', 'A HIDDEN MODE is not sent: the default counts');
  assert.equal(shortenHint(field({ ...rule, ...one }), kept, { mode: 'remote', last_name: 'Durand' }, new Set(['mode'])), null, 'an edit sends it, hidden or not');
  assert.equal(key({}, {}, one), null, 'an edited record still loading: nothing is guessed');
});

test('a pupil who leaves the modes that shorten is asked for the whole surname, until it is typed', () => {
  const stored = pupil(['in_person'], 'Du');
  assert.equal(key({ modes: ['remote'] }, stored), 'form.shortened_before');
  assert.equal(key({ modes: ['remote'], last_name: 'Durand' }, stored), null);
  assert.equal(key({}, pupil(['remote'])), null, 'never shortened: nothing to ask');
});

test('the native form shows the hint under the field, in the reader\'s words, beside its input', () => {
  const node = { id: 'n1', block: 'form@2', props: { entity: 'individual', mode: 'create', command: 'individual.create', layout: [{ fields: ['last_name'] }] } };
  const view = (modes: string[]) =>
    html(h(FormView, { node, ctx: recordsCtx(), meta: { entity: 'individual', label: '', fields: [field(rule)], states: [], commands: {} }, values: pupil(modes), labels: {}, outcome: null, touched: new Set<string>(), afterSubmit: false, state: 'idle', enabled: true, change() {}, submit() {} } as any));
  const text = textOf(view(['in_person']));
  assert.ok(text.includes('the first 2 letters are kept'), text);
  assert.ok(view(['in_person']).includes('Durand'), 'what the user typed stays in the input');
  assert.ok(!textOf(view(['remote'])).includes('letters are kept'));
});

test('a mode a form rule hides is not sent on a create: the hint reads its default (ADR 033)', () => {
  const one = field({ ...rule, when: {}, by: 'mode', by_default: 'in_person' });
  const node = { id: 'n1', block: 'form@2', props: { entity: 'individual', mode: 'create', command: 'individual.create', layout: [{ fields: ['last_name', 'mode'] }] } };
  const view = (visible: boolean) =>
    textOf(html(h(FormView, { node, ctx: recordsCtx(), meta: { entity: 'individual', label: '', fields: [one], states: [], commands: {} }, values: { mode: 'remote', last_name: 'Durand' }, labels: {}, outcome: null, rules: { mode: { visible, required: false, read_only: false } }, touched: new Set<string>(), afterSubmit: false, state: 'idle', enabled: true, change() {}, submit() {} } as any)));
  assert.ok(view(false).includes('letters are kept'), 'FORM UI HINT: a value the form does not send decided the hint');
  assert.ok(!view(true).includes('letters are kept'));
});

test('both core languages word the two hints', () => {
  for (const lang of ['en', 'fr']) {
    const t = parse(readFileSync(join(import.meta.dirname, '../../fixtures/core', `i18n.${lang}.yaml`), 'utf8'));
    assert.ok(t['form.shortened']?.includes('{letters}') && t['form.shortened_before'], lang);
  }
});
