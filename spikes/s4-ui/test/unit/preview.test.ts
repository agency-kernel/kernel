// Live form validation (planning step 5): forms preview the write on the server and show its refusal; the
// renderer evaluates no field rule itself. Covers the body a form sends (fields and a command's inputs), which
// refusal is shown where and when, the debounced latest-wins controller, the API's preview URL, and a source scan
// that refuses any renderer code reading a field rule.
import { test, mock } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { join, relative } from 'node:path';
import ts from 'typescript';
import { createPreview, createRecordsApi, formFieldMeta, formKey, refusalParams, visibleErrors, visibleRefusals, writeBody, type EntityMeta, type PreviewState, type WriteOutcome } from '@s4/runtime';

// An entity of no pack: the logic is generic, so the test names nothing a pack declares.
const META: EntityMeta = {
  entity: 'thing',
  label: 'Thing',
  fields: [
    { name: 'title', type: 'text', nullable: false, required: true, label: 'Title', rules: { min_len: 2 }, options: [] },
    { name: 'note', type: 'text', nullable: true, required: false, label: 'Note', rules: {}, options: [] },
    { name: 'owner_id', type: 'uuid', nullable: true, required: false, label: 'Owner', rules: {}, options: [], ref: 'person' },
  ],
  states: [],
  commands: {
    close: {
      label: 'Close thing',
      from: ['open'],
      fields: ['owner_id'],
      inputs: [
        { name: 'why', type: 'text', label: 'Why', required: true, options: [{ value: 'done', label: 'Done' }] },
        { name: 'detail', type: 'text', label: 'Detail', required: false, options: [] },
      ],
    },
  },
};

test('the write body: shown fields as fields, a command\'s declared inputs under `inputs`', () => {
  const v = { title: 'Ab', note: '', owner_id: 'p1', why: 'done', detail: '', hidden: 'x' };
  assert.deepEqual(writeBody(META, 'thing.update', 'edit', ['title', 'note'], v), { title: 'Ab', note: '' });
  // a create leaves out empty values: absent fields are the server's to refuse or default
  assert.deepEqual(writeBody(META, 'thing.create', 'create', ['title', 'note'], v), { title: 'Ab' });
  assert.deepEqual(writeBody(META, 'thing.close', 'edit', ['owner_id', 'why', 'detail'], v), { owner_id: 'p1', inputs: { why: 'done' } });
  assert.deepEqual(writeBody(META, 'thing.close', 'edit', ['owner_id'], v), { owner_id: 'p1' });
  // an input is described by its declaration (label, options, required), a field by the blueprint
  assert.equal(formFieldMeta(META, 'thing.close', 'why')?.label, 'Why');
  assert.equal(formFieldMeta(META, 'thing.close', 'why')?.required, true);
  assert.equal(formFieldMeta(META, 'thing.update', 'why'), undefined);
  assert.equal(formFieldMeta(META, 'thing.close', 'title')?.label, 'Title');
});

test('an input named as a reference field of the record opens on its label (G-PCW-31)', () => {
  const person = (name: string, ref: string, label_column?: string) => ({ name, type: 'uuid', nullable: true, required: false, label: name, rules: {}, options: [], ref, ...(label_column ? { label_column } : {}) });
  const input = (name: string, ref?: string) => ({ name, type: 'uuid', label: name, required: true, options: [], ...(ref ? { ref, source: { kind: 'records' } } : {}) });
  const meta: EntityMeta = {
    ...META,
    fields: [person('manager_id', 'person', 'manager_label'), person('helper_id', 'person'), person('site_id', 'site', 'site_label')],
    commands: { hand_over: { label: 'Hand over', from: [], fields: [], inputs: [input('manager_id', 'person'), input('helper_id', 'person'), input('site_id', 'person'), input('other_id', 'person'), input('plain')] } as any },
  };
  const col = (n: string) => formFieldMeta(meta, 'thing.hand_over', n)?.label_column;
  assert.equal(col('manager_id'), 'manager_label', 'INPUT LABEL COLUMN: the field of the same name gives its label column');
  assert.equal(col('helper_id'), undefined, 'a field without one gives none');
  assert.equal(col('site_id'), undefined, 'INPUT LABEL REF: a field of another target gives none');
  assert.equal(col('other_id'), undefined, 'no field of that name');
  assert.equal(col('plain'), undefined, 'an input that is no reference');
});

test('which refusal is shown, and where', () => {
  const shown = ['title', 'note', 'why'];
  const refused = (code: string, params: Record<string, string>): WriteOutcome => ({ ok: false, error: { code, params } });
  const short = refused('field.too_short', { field: 'title', min: '2' });
  assert.equal(visibleErrors(short, shown, new Set(), false), null, 'an untouched field waits for the submit');
  assert.deepEqual(visibleErrors(short, shown, new Set(['title']), false), { field: 'title', error: short.ok ? null : short.error });
  assert.deepEqual(visibleErrors(short, shown, new Set(), true)?.field, 'title');
  // command inputs are named by `input`
  assert.equal(visibleErrors(refused('command.input_required', { input: 'why', command: 'close' }), shown, new Set(['why']), false)?.field, 'why');
  // a refusal on no shown field (a guard, access, a field not on the form) is form-level, once something changed
  const guard = refused('thing.too_late', {});
  assert.equal(visibleErrors(guard, shown, new Set(), false), null);
  assert.deepEqual(visibleErrors(guard, shown, new Set(['note']), false), { error: { code: 'thing.too_late', params: {} } });
  assert.equal(visibleErrors(refused('field.missing', { field: 'elsewhere' }), shown, new Set(['note']), false)?.field, undefined);
  assert.equal(visibleErrors({ ok: true }, shown, new Set(['title']), true), null);
  assert.equal(visibleErrors(null, shown, new Set(['title']), true), null);
  // the params are shown by their labels
  assert.deepEqual(refusalParams(META, 'thing.close', { input: 'why', command: 'close' }), { input: 'Why', command: 'Close thing' });
  assert.deepEqual(refusalParams(META, 'thing.update', { field: 'title', min: '2' }), { field: 'Title', min: '2' });
});

test('every refusal of an answer is shown, each where it belongs', () => {
  const shown = ['title', 'why'];
  const short = { code: 'field.too_short', params: { field: 'title', min: '2' } };
  const why = { code: 'command.input_required', params: { input: 'why', command: 'close' } };
  const guard = { code: 'thing.too_late', params: {} };
  const out: WriteOutcome = { ok: false, error: short, errors: [short, why, guard] };
  assert.deepEqual(visibleRefusals(out, shown, new Set(['title', 'why']), false), [{ field: 'title', error: short }, { field: 'why', error: why }, { error: guard }]);
  assert.deepEqual(visibleRefusals(out, shown, new Set(), true).length, 3, 'a submit shows them all');
  assert.deepEqual(visibleRefusals(out, shown, new Set(['title']), false), [{ field: 'title', error: short }, { error: guard }], 'an untouched field still waits');
  assert.deepEqual(visibleErrors(out, shown, new Set(['why']), false), { field: 'why', error: why });
});

test('an edit and a command carry the version they were computed from; a create does not', () => {
  const v = { title: 'Ab', why: 'done', version: 4 };
  assert.deepEqual(writeBody(META, 'thing.update', 'edit', ['title'], v), { title: 'Ab', version: 4 });
  assert.deepEqual(writeBody(META, 'thing.close', 'edit', ['why'], v), { inputs: { why: 'done' }, version: 4 });
  assert.deepEqual(writeBody(META, 'thing.create', 'create', ['title'], v), { title: 'Ab' });
});

test('previews are debounced and only the latest answer counts', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const calls: { body: string; resolve: (o: WriteOutcome) => void }[] = [];
    const states: [PreviewState, WriteOutcome | null][] = [];
    const pv = createPreview<string>({
      delay: 100,
      run: (body) => new Promise((resolve) => calls.push({ body, resolve })),
      onState: (s, o) => states.push([s, o]),
    });
    pv.schedule('a');
    mock.timers.tick(50);
    pv.schedule('ab');
    mock.timers.tick(99);
    assert.equal(calls.length, 0, 'still typing');
    mock.timers.tick(1);
    assert.deepEqual(calls.map((c) => c.body), ['ab'], 'one preview for the burst, with the last value');
    pv.schedule('abc');
    mock.timers.tick(100);
    assert.equal(calls.length, 2);
    // the later request answers first; the earlier, slower answer must not overwrite it
    calls[1].resolve({ ok: true });
    await Promise.resolve();
    calls[0].resolve({ ok: false, error: { code: 'field.too_short', params: { field: 'title' } } });
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(states.at(-1), ['ok', { ok: true }]);
    assert.equal(states.filter(([s]) => s === 'refused').length, 0);
    // a submit supersedes what is in flight and what is still waiting
    pv.schedule('abcd');
    mock.timers.tick(100);
    pv.schedule('abcde');
    pv.supersede();
    mock.timers.tick(1000);
    assert.equal(calls.length, 3, 'the waiting preview never fires');
    calls[2].resolve({ ok: false, error: { code: 'x', params: {} } });
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(states.at(-1)?.[0], 'pending', 'the superseded answer is dropped');
    pv.dispose();
    pv.schedule('z');
    mock.timers.tick(1000);
    assert.equal(calls.length, 3, 'nothing after dispose');
    // mounted again (StrictMode in development unmounts and remounts once): previews run again
    pv.resume();
    pv.schedule('again');
    mock.timers.tick(1000);
    assert.equal(calls.length, 4, 'resume re-arms what dispose stopped');
    assert.equal(calls[3].body, 'again');
  } finally {
    mock.timers.reset();
  }
});

test('an answer older than the latest edit is dropped, even while that edit still waits for its debounce', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const calls: { body: string; resolve: (o: WriteOutcome) => void }[] = [];
    const states: [PreviewState, WriteOutcome | null][] = [];
    const pv = createPreview<string>({ delay: 100, run: (body) => new Promise((resolve) => calls.push({ body, resolve })), onState: (s, o) => states.push([s, o]) });
    pv.schedule('score');
    mock.timers.tick(100);
    assert.equal(calls.length, 1, 'the first edit is in flight');
    pv.schedule('score+attitude'); // a second edit, its preview not sent yet
    calls[0].resolve({ ok: true }); // the slow answer to the first edit lands now
    await new Promise((r) => setImmediate(r));
    assert.notDeepEqual(states.at(-1), ['ok', { ok: true }], 'an answer about a value the user has since changed is never shown as the form\'s state');
    assert.equal(states.at(-1)?.[0], 'pending', 'the form still waits for the answer about what it now holds');
    mock.timers.tick(100);
    assert.deepEqual(calls.map((c) => c.body), ['score', 'score+attitude']);
    calls[1].resolve({ ok: true });
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(states.at(-1), ['ok', { ok: true }]);
    pv.dispose();
  } finally {
    mock.timers.reset();
  }
});

test('a form state belongs to one record, one set of command args, one command', () => {
  const edit = { entity: 'thing', mode: 'edit', command: 'thing.update', args: { id: 'params.id' }, record: { query: 'q.thing.one', args: { id: 'params.id' } } };
  const create = { entity: 'note', mode: 'create', command: 'note.add', args: { thing: 'params.id' } };
  const at = (id: string) => ({ params: { id } });
  assert.notEqual(formKey(edit, at('a')), formKey(edit, at('b')), 'another record');
  // a create form has no record: what it writes to is in its command args (a note on thing A, then on thing B)
  assert.notEqual(formKey(create, at('a')), formKey(create, at('b')), 'a create form on another target');
  assert.notEqual(formKey(edit, at('a')), formKey({ ...edit, command: 'thing.close' }, at('a')), 'another command');
  assert.notEqual(formKey(create, at('a')), formKey({ ...create, entity: 'other', command: 'other.add' }, at('a')), 'another entity');
  assert.notEqual(formKey(edit, at('a')), formKey({ ...edit, mode: 'create' }, at('a')), 'another mode');
  assert.equal(formKey(edit, at('a')), formKey({ ...edit }, { params: { id: 'a' }, other: 1 }), 'the same form on the same record keeps its state');
});

test('the records API previews with ?dry_run=true and reads the would-be record', async () => {
  const seen: { url: string; method: string; body: string }[] = [];
  const answers: [number, unknown][] = [
    [200, { dry_run: true, record: { id: 'r1', title: 'Ab', _can: { edit: true } } }],
    [422, { code: 'command.input_required', params: { input: 'why', command: 'close' }, status: 422 }],
    [201, { id: 'r2', title: 'Ab' }],
  ];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: any) => {
    seen.push({ url, method: init.method, body: init.body });
    const [status, j] = answers.shift()!;
    return new Response(JSON.stringify(j), { status });
  }) as any;
  try {
    const cedar = { roles: { r: { queries: [], commands: ['thing.update', 'thing.close', 'thing.create'], attributes: { capabilities: [] } } } };
    const a = createRecordsApi({ tenant: 't', commands: [], cedar, queries: {} }, ['r'], 'http://x', 'tok');
    const p1 = await a.command('thing.update', { id: 'r1' }, { title: 'Ab' }, { dryRun: true });
    assert.deepEqual(seen[0], { url: 'http://x/v1/records/thing/r1?dry_run=true', method: 'PATCH', body: '{"title":"Ab"}' });
    assert.equal(p1.ok && p1.record?.title, 'Ab');
    assert.equal(p1.ok && p1.record?.can['thing.update'], true);
    const p2 = await a.command('thing.close', { id: 'r1' }, { inputs: {} }, { dryRun: true });
    assert.equal(seen[1].url, 'http://x/v1/records/thing/r1/close?dry_run=true');
    assert.equal(!p2.ok && p2.field, 'why', 'an input refusal names its input');
    const p3 = await a.command('thing.create', {}, { title: 'Ab' });
    assert.equal(seen[2].url, 'http://x/v1/records/thing', 'the real write has no flag');
    assert.equal(p3.ok && p3.record?.id, 'r2');
  } finally {
    globalThis.fetch = real;
  }
});

// No renderer code reads a field rule: validity is the server's answer (preview), never re-derived on the client.
// Type declarations may name the served props (they are display hints); reading one is refused.
const SPIKE = join(import.meta.dirname, '..', '..');
const RULE_PROPS = new Set(['min_len', 'max_len', 'format_pattern', 'required_when']);
function walk(p: string): string[] {
  if (!existsSync(p)) return [];
  if (statSync(p).isFile()) return [p];
  return readdirSync(p).flatMap((n) => (['node_modules', 'dist', 'out'].includes(n) ? [] : walk(join(p, n)))).filter((f) => /\.tsx?$/.test(f));
}
export function ruleReads(file: string, text: string): string[] {
  const src = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out: string[] = [];
  const visit = (n: ts.Node) => {
    const name = ts.isPropertyAccessExpression(n) ? n.name.text : ts.isElementAccessExpression(n) && ts.isStringLiteral(n.argumentExpression) ? n.argumentExpression.text : null;
    const destructured = ts.isBindingElement(n) ? (n.propertyName ?? n.name).getText(src) : null;
    const hit = name ?? destructured;
    if (hit && RULE_PROPS.has(hit)) out.push(`${relative(SPIKE, file)}:${src.getLineAndCharacterOfPosition(n.getStart()).line + 1} ${hit}`);
    n.forEachChild(visit);
  };
  visit(src);
  return out;
}

test('no renderer code reads a field rule (forms validate through the server preview)', () => {
  const files = ['runtime/src', 'web/src', 'native/src', 'native/App.tsx'].flatMap((d) => walk(join(SPIKE, d)));
  assert.ok(files.length > 5);
  const found = files.flatMap((f) => ruleReads(f, readFileSync(f, 'utf8')));
  assert.deepEqual(found, []);
  // the scan sees a read, in each form it can take
  assert.equal(ruleReads('x.ts', 'const a = m.rules.min_len; const b = m["format_pattern"]; const { max_len } = r;').length, 3);
  assert.equal(ruleReads('x.ts', 'type R = { min_len?: number; format_pattern?: string };').length, 0);
});
