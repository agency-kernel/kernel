// compare@1 (G-PCL-22): records side by side, one column each. Its example is a valid node, its props are closed and
// bounded, the validator reads every field it names, a reader who may not read the page's record gets no block, and
// the native block lists each field with its value in every record.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, Node } from '@s4/schema';
import { compareArgs, leftOut } from '../../web/src/blocks/compare/logic.ts';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { CompareView } = await import('../../web/src/blocks/compare/native.tsx');
const TENANT = 'oakridge-tutoring';
const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/compare/examples.yaml'), 'utf8')).cases;
/** The clients that draw it; one without it gets the notice. */
const DRAWN_BY = ['web-1', 'native-1.4'];
const node = () => structuredClone(cases[0].node);
/** The report page with the example under its detail, narrowed to the page's record. */
const withCompare = (change: (n: any, files: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    const p = f.pages['page.report'];
    p.data = { ...(p.data ?? {}), section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
    p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
    const n = node();
    change(n, f);
    p.layout.children[0].tabs[0].children.push(n);
  });

test('compare: the example is a valid node, its props closed and bounded', () => {
  assert.ok(Node.safeParse(node()).success);
  const ok = (over: object) => BLOCK_PROPS['compare@1'].safeParse({ ...node().props, ...over }).success;
  assert.ok(ok({}));
  assert.equal(ok({ max: 1 }), false, 'COMPARE: AT LEAST 2 RECORDS');
  assert.equal(ok({ max: 7 }), false, 'COMPARE: AT MOST 6 RECORDS');
  assert.equal(ok({ sections: [] }), false, 'COMPARE: A SECTION');
  assert.equal(ok({ heading: undefined }), false, 'COMPARE: A HEADING');
  assert.equal(ok({ colour: 'red' }), false, 'COMPARE: NO OTHER PROP');
  // a page data entry's rows are not limited to `max`: its own list only
  assert.equal(ok({ query: undefined }), false, 'COMPARE: A LIST');
  assert.equal(ok({ query: undefined, source: 'list' }), false, 'COMPARE: NOT A PAGE DATA ENTRY');
});

test('compare: every field it names is one its query returns', () => {
  assert.deepEqual(withCompare().errors, []);
  for (const [what, change] of [
    ['heading', (n: any) => (n.props.heading = 'nope')],
    ['subheading', (n: any) => (n.props.subheading = { field: 'nope' })],
    ['row', (n: any) => n.props.sections[0].fields.push('nope')],
  ] as const)
    assert.ok(withCompare(change).errors.some((e) => e.code === 'ui.ref.unknown_field' && e.params.field === 'nope'), `COMPARE: UNKNOWN ${what.toUpperCase()} FIELD`);
});

test('compare: not sent without its list, or without the record that narrows it', () => {
  const sent = (drop?: string, client = 'web-1') => {
    const { bundle } = withCompare((_, f) => drop && (f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== drop)));
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: 'large', client: core.clients.find((c) => c.id === client)!, locale: 'en', route: 'page.report' }).doc;
    let hit = false;
    walkDoc(doc.root, (n: any) => void (hit ||= n.id === 'compare' && n.block === 'compare@1'));
    return hit;
  };
  for (const c of DRAWN_BY) assert.equal(sent(undefined, c), true, `COMPARE: SENT TO ${c}`);
  assert.equal(sent('q.report_sections.list'), false, 'COMPARE: NOT WITHOUT ITS LIST');
  assert.equal(sent('q.report_section.one'), false, 'COMPARE: NOT WITHOUT THE RECORD');
});

test('compare: asks for what it draws, and says how many are left out', () => {
  assert.deepEqual(compareArgs({}), { limit: '4' });
  assert.deepEqual(compareArgs({ max: 3 }), { limit: '3' });
  assert.equal(leftOut({ rows: [1, 2, 3], total: 5 }), 2);
  assert.equal(leftOut({ rows: [1, 2], total: 2 }), 0);
  assert.equal(leftOut({ rows: [1, 2] }), 0, 'no total: nothing claimed');
});

test('compare, native: each field with its value in every record; error, loading and empty states', () => {
  const field = (name: string, label: string, extra = {}) => ({ name, type: 'string', nullable: true, required: false, label, rules: {}, options: [], ...extra });
  const meta: any = { entity: 'report_section', label: 'Section', fields: [field('role', 'Role', { options: [{ value: 'tutor', label: 'The tutor' }] }), field('returned_reason', 'Reason'), field('submitted_at', 'Handed in', { type: 'timestamp' })], states: [{ value: 'draft', label: 'Being written' }], status_field: 'status', commands: {}, messages: {} };
  const draw = (data: object, n: any = node()) => textOf(html(h(CompareView, { node: n, ctx: recordsCtx(), meta, data: { res: { rows: [], can: {} }, loading: false, error: null, ...data } as any })));
  const out = draw({ res: { rows: [{ id: 'a', role: 'tutor', status: 'draft', returned_reason: 'Too short' }, { id: 'b', role: 'lead', status: 'draft', returned_reason: 'Late' }], total: 3, can: {} } });
  for (const t of ['Side by side', 'The tutor', 'Being written', 'The session', 'Why it was sent back', 'Too short', 'Late', '1 more not shown']) assert.ok(out.includes(t), `COMPARE NATIVE: ${t} in ${out}`);
  const failed = draw({ error: { code: 'network.unreachable', params: {} } });
  assert.ok(failed.includes('This cannot be shown right now.'), `COMPARE NATIVE: A FAILED READ IS SAID in ${failed}`);
  assert.ok(!failed.includes('Nothing here yet'), 'COMPARE NATIVE: AN ERROR IS NOT AN EMPTY LIST');
  assert.ok(draw({}).includes('Nothing here yet'), 'COMPARE NATIVE: EMPTY IS SAID');
  const own = { ...node(), props: { ...node().props, empty: { label: 'No assessment yet' } } };
  assert.ok(draw({}, own).includes('No assessment yet'), 'COMPARE NATIVE: ITS OWN EMPTY TEXT');
  assert.notEqual(draw({ loading: true }), draw({}), 'loading is not empty');
});
