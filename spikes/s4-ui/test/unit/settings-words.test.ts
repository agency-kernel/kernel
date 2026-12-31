// kds-settings-words: every choice an agency can make in its settings has words, in each core language, and only a page
// that shows the settings carries them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

type Key = { key: string; type: string; scopes?: string[]; allowed?: unknown[]; default?: unknown };
const read = (p: string) => parse(readFileSync(new URL(`../../../../${p}`, import.meta.url), 'utf8'));
const keys: Key[] = Object.values(read('packs/core/config-registry.yaml')).flatMap((v) => (Array.isArray(v) ? v : [])).filter((k: any) => k?.key);
const offered = keys.filter((k) => k.scopes?.includes('tenant') && k.allowed?.length);

test('every choice of an agency\'s settings has words in each language', () => {
  assert.ok(offered.length > 40, `the registry was read (${offered.length})`);
  for (const [lang, texts] of Object.entries(core.i18n)) {
    const wordless = offered.flatMap((k) =>
      k.allowed!.map(String).filter((v) => !texts[`settings.option.${k.key}.${v}`]).flatMap((v) => v.split(':').filter((part) => !/^\d+$/.test(part) && !texts[`word.${part}`]).map((part) => `${k.key}: ${part}`)));
    assert.deepEqual([...new Set(wordless)], [], `A CHOICE HAS ITS WORDS (${lang}: add word.<value> to fixtures/core/i18n.${lang}.yaml)`);
  }
});

test('the words go with the settings, and with no other page', () => {
  const { bundle } = bundleFor('oakridge-tutoring');
  const of = (route: string) => Object.keys((compileScreen(bundle, { roles: ['manager'], size: 'expanded', client: core.clients[0], locale: 'en', route }).doc as any).strings).filter((k) => k.startsWith('word.'));
  assert.ok(of('page.settings').length > 100, 'THE SETTINGS CARRY THE WORDS');
  assert.deepEqual(of('page.learners'), [], 'NO OTHER PAGE CARRIES THE WORDS');
});
