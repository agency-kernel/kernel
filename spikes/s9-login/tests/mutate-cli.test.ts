// The spike mutation runner must not read as a pass when it proves nothing (review round 2): non-zero exit on a
// survivor, a run cut short, an unknown id or `from:` value, and an empty selection.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { exitCodeFor } from './mutate-exit.ts';

test('mutation runner exit code: survivors and short runs fail', () => {
  assert.equal(exitCodeFor([{ killed: true }, { killed: true }], 2), 0, 'all killed passes');
  assert.equal(exitCodeFor([{ killed: true }, { killed: false }], 2), 1, 'a survivor fails the run');
  assert.equal(exitCodeFor([{ killed: true }], 2), 1, 'a run cut short fails');
  assert.equal(exitCodeFor([], 0), 1, 'nothing run fails');
});

test('mutation runner refuses unknown ids, unknown from: and an empty selection', () => {
  const run = (arg: string) => spawnSync('node', [new URL('./mutate.ts', import.meta.url).pathname, arg], { encoding: 'utf8', env: process.env });
  for (const arg of ['no-such-mutation', 'from:no-such-mutation', ',']) {
    const r = run(arg);
    assert.equal(r.status, 2, `${arg}: exit ${r.status} (${r.stderr.trim().slice(0, 120)})`);
  }
});
