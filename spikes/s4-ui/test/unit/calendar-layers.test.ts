// G55, schema half: a calendar page may declare `layers` and `layer_label` (the renderer's B9 layers). The compiler
// accepts them, sends them in the document, prunes a layer whose query the reader may not run, and refuses a layer
// the schema does not allow (a duplicate id, an unknown key).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const LAYERS = [
  { id: 'holidays', label: 'Holidays', query: 'q.holidays', event: { title: 'name', start: 'starts_on', end: 'ends_on' }, tone: 'category.2', choose: { field: 'kind', label: 'Kind', options: ['holiday', 'closure'], value: 'holiday' } },
  { id: 'notes', label: 'My notes', query: 'q.notes', event: { title: 'note', start: 'valid_from' }, default_on: false, color_by: { field: 'kind', tone_map: { one_off: 'category.5' } } },
];

/** Oakridge with two layer queries; the coordinator may run both, the tutor only the holidays. */
function withLayers(layers: unknown[], extra: Record<string, unknown> = {}) {
  return bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.holidays'] = { entity: 'period', kind: 'list', fields: ['id', 'name', 'starts_on', 'ends_on', 'kind'] };
    f.tenant.queries['q.notes'] = { entity: 'availability', kind: 'list', fields: ['id', 'note', 'valid_from', 'kind'] };
    f.cedar.roles.coordinator.queries.push('q.holidays', 'q.notes');
    if (f.cedar.roles.tutor) f.cedar.roles.tutor.queries.push('q.holidays');
    const cal = f.pages['page.calendar'].layout.children.find((n: any) => n.block === 'calendar@1');
    cal.props = { ...cal.props, layer_label: 'Sessions', layers, ...extra };
  });
}
const calendarOf = (doc: any): any => {
  let hit: any = null;
  const visit = (n: any) => {
    if (hit || !n || typeof n !== 'object') return;
    if (n.type === 'block' && n.block === 'calendar@1') hit = n;
    Object.values(n).forEach(visit);
  };
  visit(doc.root);
  return hit;
};
const web = () => core.clients.find((c) => c.id === 'web-1')!;

test('a calendar page with layers compiles, and the document carries them', () => {
  const { bundle, errors } = withLayers(LAYERS);
  assert.deepEqual(errors, [], 'G55: the calendar schema accepts layers and layer_label');
  const cal = calendarOf(compileScreen(bundle, { roles: ['coordinator'], size: 'expanded', client: web(), locale: 'en', route: 'page.calendar' }).doc);
  assert.ok(cal, 'the calendar is in the document');
  assert.equal(cal.props.layer_label, 'Sessions');
  assert.deepEqual(cal.props.layers.map((l: any) => l.id), ['holidays', 'notes']);
  assert.deepEqual(cal.props.layers[0].choose, LAYERS[0].choose);
  assert.equal(cal.props.layers[1].default_on, false);
});

test('a layer whose query the reader may not run is pruned; the others stay', () => {
  const { bundle, errors } = withLayers(LAYERS);
  assert.deepEqual(errors, []);
  for (const role of ['tutor']) {
    const cal = calendarOf(compileScreen(bundle, { roles: [role], size: 'expanded', client: web(), locale: 'en', route: 'page.calendar' }).doc);
    assert.ok(cal, `${role} sees the calendar`);
    assert.deepEqual(cal.props.layers.map((l: any) => l.id), ['holidays'], `${role}: the notes layer is gone`);
  }
});

test('the schema refuses a layer it does not allow', () => {
  const props = (layers: unknown[]) => ({ query: 'q.sessions.calendar', views: ['agenda'], event: { title: 'title', start: 'starts_at', end: 'ends_at' }, layers });
  assert.ok(BLOCK_PROPS['calendar@1'].safeParse(props(LAYERS)).success);
  assert.ok(!BLOCK_PROPS['calendar@1'].safeParse(props([LAYERS[0], LAYERS[0]])).success, 'a duplicate id');
  assert.ok(!BLOCK_PROPS['calendar@1'].safeParse(props([{ ...LAYERS[0], id: 'main' }])).success, 'main is the block own items');
  assert.ok(!BLOCK_PROPS['calendar@1'].safeParse(props([{ ...LAYERS[0], colour: 'red' }])).success, 'an unknown key');
  assert.ok(!BLOCK_PROPS['calendar@1'].safeParse(props([{ ...LAYERS[0], query: undefined }])).success, 'a layer without its query');
});

test('G69: a start field of type date is read with YYYY-MM-DD bounds, an instant field with instants', async () => {
  const { readWindow, startTypeOf } = await import('@s4/runtime');
  assert.deepEqual(readWindow('2027-03-15', '2027-03-21', 'date'), { from: '2027-03-13', to: '2027-03-23' });
  assert.deepEqual(readWindow('2027-03-15', '2027-03-21', 'timestamptz'), { from: '2027-03-13T00:00:00.000Z', to: '2027-03-23T00:00:00.000Z' });
  assert.deepEqual(readWindow('2027-03-15', '2027-03-21'), readWindow('2027-03-15', '2027-03-21', 'timestamptz'), 'no type: instants, as before');
  const meta = { fields: [{ name: 'starts_on', type: 'date' }, { name: 'valid_from', type: 'timestamptz' }] };
  assert.equal(startTypeOf(meta, 'starts_on'), 'date');
  assert.equal(startTypeOf(meta, 'valid_from'), 'timestamptz');
  assert.equal(startTypeOf(null, 'starts_on'), undefined, 'metadata not known yet');
  assert.equal(startTypeOf({ code: 'not_found' } as any, 'starts_on'), undefined, 'a refused metadata read (no fields) is an unknown type, never a throw');
});
