// The colours an agency may set: the server decides (crates/manifest/src/theme.rs), the console shows
// the same answer before publishing. Both run the shared cases in crates/manifest/tests/theme.cases.json.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { contrastPairs, validateTheme } from '@s4/compiler/src/tokens.ts';

const read = (path: string) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
const core = read('../../fixtures/core/tokens.core.tokens.json');
const resolver = read('../../fixtures/core/tokens.resolver.json');
const file = read('../../../../crates/manifest/tests/theme.cases.json');

test('the shared theme cases hold in the compiler', () => {
  assert.deepEqual([...file.pairs].sort(), [...contrastPairs(core)].sort(), 'OTHER PAIRS than the server');
  assert.equal(file.cases.length, 33, 'a case left the file, or a new one is not counted');
  for (const c of file.cases) {
    const low = validateTheme(core, resolver, c.own, c.pack).filter((e) => e.code === 'ui.theme.contrast_low');
    assert.deepEqual([...new Set(low.map((e) => e.params?.scheme))].sort(), c.low, `THEME CASES UI: ${c.name}`);
  }
});
