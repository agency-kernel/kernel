// GO5 comparator on broken input: a name kept with different bytes is reported; new names are not.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { reusedNames } from '../../scripts/asset-names.ts';

test('GO5: a reused asset name with different bytes is reported', () => {
  const t = mkdtempSync(join(tmpdir(), 'go5-'));
  for (const [dir, files] of [
    ['a', { 'assets/index-abc.js': 'v1', 'assets/lazy.js': 'v1', 'index.html': 'a', 'docs/x.json': '1' }],
    ['b', { 'assets/index-def.js': 'v2', 'assets/lazy.js': 'v2', 'index.html': 'b', 'docs/x.json': '2' }],
  ] as const) {
    for (const [p, body] of Object.entries(files)) {
      mkdirSync(join(t, dir, p, '..'), { recursive: true });
      writeFileSync(join(t, dir, p), body);
    }
  }
  const ignore = (rel: string) => rel === 'index.html' || rel.startsWith('docs/');
  assert.deepEqual(reusedNames(join(t, 'a'), join(t, 'b'), ignore), ['assets/lazy.js']);
  assert.deepEqual(reusedNames(join(t, 'a'), join(t, 'a'), ignore), []);
});
