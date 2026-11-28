// Design rule: every prop that references a command, query, page data source, route or plugin action is
// declared as such in the block's props schema (typed ref kinds). The pruner and the validator walk
// references by these declarations, so a ref kind must never hide under another name, and a ref name
// must never be used for a plain value.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Action, BLOCK_PROPS, REF_KINDS, refFields, pluginBlockSchema } from '@s4/schema';

test('every block props schema declares its references with typed ref kinds, by their kind name', () => {
  const seen: string[] = [];
  for (const [block, schema] of Object.entries({ ...BLOCK_PROPS, action: Action })) {
    const fields = refFields(schema);
    for (const f of fields) {
      seen.push(`${block}:${f.path}:${f.kind}`);
      assert.equal(f.name, f.kind, `${block}: ${f.path} is a ${f.kind} ref under another name`);
    }
    for (const p of refFields(schema, { plain: true })) assert.ok(!REF_KINDS.includes(p.name as any), `${block}: ${p.path} uses a ref name for a plain value`);
  }
  for (const k of REF_KINDS) assert.ok(seen.some((s) => s.endsWith(`:${k}`)), `no schema declares a ${k} ref`);
  console.log(`REFS ${seen.length} typed reference fields over ${Object.keys(BLOCK_PROPS).length} block schemas + actions`);
});

test('plugin blocks get a strict schema from their declaration', () => {
  const s = pluginBlockSchema({ props: { query: 'query', title: 'label', plugin: 'plugin' } });
  assert.equal(s.safeParse({ query: 'q.a', title: 'x', plugin: 'esign.request' }).success, true);
  assert.equal(s.safeParse({ query: 'q.a', command: 'invoice.void' }).success, false, 'undeclared prop accepted');
  assert.deepEqual(refFields(s).map((f) => f.kind).sort(), ['plugin', 'query']);
  assert.throws(() => pluginBlockSchema({ props: { open: 'command' } }), /ref name/);
});
