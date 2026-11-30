// G5 / U1 French: the renderer asks the metadata in the reader's language (`/v1/meta/<entity>?locale=`), so option,
// state and field labels come in it; the server answers in English where the pack has no text in that language. The
// pack's French texts name only keys the English file has, with the same placeholders.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { createRecordsApi } from '@s4/runtime';

const tenant = { tenant: 't', commands: [], queries: {} };

test('the metadata is asked in the reader\'s language, and only then', async () => {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response('{"entity":"learner","fields":[]}'))) as any;
  try {
    await createRecordsApi(tenant, ['tutor'], 'http://api.test', 't', { locale: 'fr' }).meta('learner');
    await createRecordsApi(tenant, ['tutor'], 'http://api.test', 't').meta('learner');
    assert.deepEqual(sent, ['http://api.test/v1/meta/learner?locale=fr', 'http://api.test/v1/meta/learner']);
  } finally {
    globalThis.fetch = real;
  }
});

test('the pack\'s French texts name English keys, with the same placeholders', () => {
  const read = (lang: string) => parse(readFileSync(new URL(`../../../../packs/tutoring/i18n/${lang}.yaml`, import.meta.url), 'utf8')) as Record<string, string>;
  const [en, fr] = [read('en'), read('fr')];
  const holes = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
  for (const [k, v] of Object.entries(fr)) {
    assert.ok(k in en, `${k}: no English text`);
    assert.deepEqual(holes(v), holes(en[k]), k);
    assert.notEqual(v.trim(), '', k);
  }
  // the report form's options, as the demo shows them
  assert.equal(fr['option.report_section.activities.exercises'], 'Exercices');
  assert.equal(fr['state.report_section.draft'], 'Brouillon');
});
