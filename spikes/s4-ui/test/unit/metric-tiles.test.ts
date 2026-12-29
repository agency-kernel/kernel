// G-PCW-11: a tile reads one of the pack's declared measures (`kind: metric`, ADR 025), its caption quotes figures of
// the same read, and tiles that read their own figure have a budget of their own beside the page's six queries.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, pageQueries } from '@s4/compiler';
import { captionText, createRecordsApi } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const HELD = { entity: 'occurrence', kind: 'metric', metric: 'sessions_held_share', fields: ['value', 'part', 'whole', 'delivery_mode__remote'], args: { by: 'delivery_mode' } };
const CAPTION = { en: '{part} of {whole} sessions', fr: '{part} séances sur {whole}' };

/** oakridge's learners page with its active tile reading the share of sessions held, its caption quoting both counts. */
const build = (mutate: (q: any, tile: any, f: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    const q = structuredClone(HELD);
    f.tenant.queries['q.kpi.held'] = q;
    for (const l of f.tenant.locales) f.i18n[l]['kpi.held_of'] = (CAPTION as any)[l] ?? CAPTION.en;
    const tile = f.pages['page.learners'].layout.children.find((n: any) => n.id === 'kpis').children.find((n: any) => n.id === 'kpi_active');
    tile.props = { query: 'q.kpi.held', label: 'Held', value: 'value', format: 'percent', caption: { t: 'kpi.held_of' }, caption_values: ['part', 'whole'] };
    mutate(q, tile, f);
  });
const codes = (mutate: (q: any, tile: any, f: any) => void) => build(mutate).errors.map((e) => e.code);

test('a tile over a declared measure validates', () => {
  assert.deepEqual(build().errors, []);
});

test('a tile over a measure reaches only the roles that may run its query', () => {
  const { bundle } = build((_q, _t, f) => f.cedar.roles.manager.queries.push('q.kpi.held'));
  const sent = (role: string) => JSON.stringify(compileScreen(bundle, { roles: [role], size: 'expanded', client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: 'page.learners' }).doc);
  assert.ok(sent('manager').includes('q.kpi.held'));
  assert.ok(!sent('coordinator').includes('q.kpi.held'), 'A FIGURE SENT TO A ROLE THAT MAY NOT READ IT');
});

test('a measure query names a measure of its entity, its figures and its declared cuts', () => {
  assert.ok(codes((q) => (q.metric = 'nope')).includes('ui.query.unknown_metric'), 'AN UNKNOWN MEASURE PASSED');
  assert.ok(codes((q) => (q.metric = 'toString')).includes('ui.query.unknown_metric'), 'an object member is no measure');
  assert.ok(codes((q) => delete q.metric).includes('ui.query.unknown_metric'), 'no measure at all');
  assert.ok(codes((q) => (q.metric = 'capacity_used')).includes('ui.query.unknown_metric'), "another entity's measure");
  assert.ok(codes((q) => (q.args.by = 'delivery_mode,status')).includes('ui.query.not_a_dimension'), 'A FIELD THE MEASURE IS NOT CUT BY PASSED');
  assert.ok(codes((q) => q.fields.push('site_id')).includes('ui.query.unknown_field'), 'a column of the record');
  assert.ok(codes((q) => q.fields.push('delivery_mode__nowhere')).includes('ui.query.unknown_field'), 'an unknown category');
  assert.ok(codes((q) => delete q.args).includes('ui.query.unknown_field'), 'a category without its cut');
  assert.ok(codes((q) => (q.metric = 'hours_done')).includes('ui.query.unknown_field'), 'a sum has no part and whole');
  const refused = (entity: string, metric: string, field: string) => {
    const found = codes((q) => (Object.assign(q, { entity, metric, fields: ['value', field] }), delete q.args));
    assert.ok(!found.includes('ui.query.unknown_metric'), metric);
    return found.includes('ui.query.unknown_field');
  };
  assert.ok(!refused('occurrence', 'session_length', 'whole'), 'A MEDIAN SAYS OF HOW MANY');
  assert.ok(!refused('site_profile', 'days_to_open', 'whole'), 'AN AVERAGE SAYS OF HOW MANY');
  assert.ok(refused('occurrence', 'session_length', 'part'), 'a median has no part');
  assert.ok(refused('occurrence', 'hours_done', 'whole'), 'A SUM SAYS OF HOW MANY');
  assert.ok(codes((q) => (q.kind = 'count')).includes('ui.query.unknown_metric'), 'a count names no measure');
  assert.ok(codes((q) => (q.args.distinct = 'beneficiary_id')).includes('ui.query.arg_not_taken'), 'an argument the route refuses');
  assert.ok(codes((_q, t) => (t.props.args = { by: 'status' })).includes('ui.query.arg_not_taken'), 'A TILE CUT THE MEASURE AGAIN');
  assert.deepEqual(codes((_q, t) => (t.props.args = { 'f.kind': 'tutorial' })), [], 'a tile narrows it');
});

test('a share says how it is written: 0.75 is not 75%', () => {
  assert.ok(codes((_q, t) => delete t.props.format).includes('ui.tile.figure_format'), 'A SHARE WITHOUT ITS FORMAT PASSED');
  const sum = (q: any, t: any) => (Object.assign(q, { metric: 'hours_done', fields: ['value'] }), delete t.props.format, delete t.props.caption, delete t.props.caption_values);
  assert.ok(!codes(sum).includes('ui.tile.figure_format'), 'a sum needs none');
});

test('only a tile reads a measure', () => {
  const add = (n: any) => codes((_q, _t, f) => f.pages['page.learners'].layout.children.push(n));
  assert.ok(add({ type: 'block', id: 'c', block: 'chart@1', props: { query: 'q.kpi.held', by: 'delivery_mode', counts: [{ label: 'Held' }] } }).includes('ui.query.wrong_kind'), 'A CHART OVER A MEASURE PASSED');
  assert.ok(add({ type: 'block', id: 'l', block: 'table@1', props: { query: 'q.kpi.held', columns: ['value'] } }).includes('ui.query.wrong_kind'));
  assert.ok(add({ type: 'region', id: 'r', label: 'R', title: { count: { query: 'q.kpi.held' } }, children: [] }).includes('ui.query.wrong_kind'));
  const shared = (block: string, props: any) => codes((_q, _t, f) => ((f.pages['page.learners'].data ??= {}).held = { query: 'q.kpi.held' }, f.pages['page.learners'].layout.children.push({ type: 'block', id: 's', block, props: { source: 'held', ...props } })));
  assert.deepEqual(shared('tile@1', { label: 'Held', value: 'value', format: 'percent' }), [], 'tiles share one read');
  assert.ok(shared('table@1', { columns: ['value'] }).includes('ui.query.wrong_kind'));
});

test('a caption quotes exactly the figures it names, in every language', () => {
  const said = (mutate: (q: any, tile: any, f: any) => void) => codes(mutate).includes('ui.tile.caption_values');
  assert.ok(said((_q, _t, f) => (f.i18n[f.tenant.locales.at(-1)]['kpi.held_of'] = 'Sessions held')), 'A LANGUAGE WITHOUT ITS FIGURES PASSED');
  assert.ok(said((_q, t) => (t.props.caption_values = ['part'])), 'a figure quoted and not named');
  assert.ok(said((_q, t) => delete t.props.caption), 'figures and no caption');
  assert.ok(said((_q, t) => delete t.props.caption_values), 'BRACES WITHOUT FIGURES PASSED');
  assert.ok(said((_q, t) => Object.assign(t.props, { query: 'q.learners.list', value: 'id', caption: '{name}', caption_values: ['name'] })), 'a list has no figures');
  assert.ok(codes((_q, t) => ((t.props.caption = '{other}'), (t.props.caption_values = ['other']))).includes('ui.ref.unknown_field'), 'a figure the query does not read');
  assert.ok(!said((_q, t) => (t.props.caption = '{part} / {whole} ({part})')), 'a figure may be quoted twice');
});

test('a period narrows a tile over a measure, not a tile over a list', () => {
  const bar = (f: any) => f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['kpi_active'], field: 'starts_at' } });
  assert.deepEqual(codes((_q, _t, f) => bar(f)), []);
  assert.ok(codes((_q, t, f) => (bar(f), Object.assign(t.props, { query: 'q.learners.list', value: 'id', caption_values: undefined, caption: undefined }))).includes('ui.filter.unknown_target'));
});

test('tiles that read their own figure have a budget of their own', () => {
  const tile = (i: number, props = {}) => ({ type: 'block', id: `x${i}`, block: 'tile@1', props: { query: 'q.kpi.held', label: 'Held', value: 'value', ...props } });
  const page = (n: number, props = {}) => ({ data: { a: { query: 'q.a' } }, layout: { type: 'grid', id: 'g', children: Array.from({ length: n }, (_, i) => tile(i, props)) } });
  const own = new Set(['q.kpi.held']);
  assert.deepEqual(pageQueries(page(8), own), { page: 1, lazy: 0, figures: 8 });
  assert.equal(pageQueries(page(3, { compare: 'previous' }), own).figures, 6, 'A TILE THAT COMPARES READS TWICE');
  assert.equal(pageQueries(page(2, { query: 'q.list' }), own).page, 3, 'a tile over a list is a query of the page');
  const errs = (n: number) => codes((_q, _t, f) => f.pages['page.learners'].layout.children.push({ type: 'grid', id: 'more', children: Array.from({ length: n }, (_, i) => tile(i)) }));
  assert.ok(!errs(11).includes('ui.limit.figures') && !errs(11).includes('ui.limit.queries'), 'TWELVE FIGURES ARE NOT ALLOWED');
  assert.ok(errs(12).includes('ui.limit.figures'), 'A THIRTEENTH FIGURE PASSED');
});

test('the measure is read from its route; an absent figure stays absent', async () => {
  const real = globalThis.fetch;
  const sent: string[] = [];
  const answer = { id: 'sessions_held_share', value: '0.75', part: 3, whole: 4, by: { delivery_mode: { in_person: { value: '1' } } } };
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response(JSON.stringify(answer), { status: 200 }))) as any;
  try {
    const api = createRecordsApi({ tenant: 't', commands: [], queries: { 'q.kpi.held': HELD as any } }, ['manager'], 'http://api.test', 't');
    const r = await api.query('q.kpi.held', { filter: '{"field":"starts_at","op":"relative","span":"this_month"}' });
    const u = new URL(sent[0]);
    assert.equal(u.pathname, '/v1/metrics/occurrence/sessions_held_share');
    assert.equal(u.searchParams.get('by'), 'delivery_mode');
    assert.equal(JSON.parse(u.searchParams.get('filter')!).span, 'this_month');
    assert.deepEqual([r.rows[0].value, r.rows[0].part, r.rows[0].whole], [0.75, 3, 4]);
    assert.equal(r.rows[0].delivery_mode__remote, null, 'AN ABSENT FIGURE BECAME A NUMBER');
  } finally {
    globalThis.fetch = real;
  }
});

test('a category without records is 0 where records are counted or summed, and nothing for a share or an average', async () => {
  const real = globalThis.fetch;
  globalThis.fetch = (async () => new Response(JSON.stringify({ value: '12.5', by: { delivery_mode: { in_person: { value: '12.5' } } } }), { status: 200 })) as any;
  try {
    const { bundle } = build((q) => (Object.assign(q, { metric: 'hours_done', fields: ['value'] }), delete q.measure));
    assert.equal((bundle.files.tenant.queries['q.kpi.held'] as any).measure, 'sum', 'THE PACK SAYS WHAT IS MEASURED');
    for (const [measure, none] of [['count', 0], ['distinct', 0], ['sum', 0], ['average', null], ['median', null], ['share', null], ['ratio', null]] as const) {
      const api = createRecordsApi({ tenant: 't', commands: [], queries: { 'q.k': { entity: 'occurrence', kind: 'metric', metric: 'm', measure, fields: ['value', 'delivery_mode__remote'] } } }, ['manager'], 'http://api.test', 't');
      assert.equal((await api.query('q.k', {})).rows[0].delivery_mode__remote, none, `NO RECORD OF A CATEGORY: ${measure}`);
    }
  } finally {
    globalThis.fetch = real;
  }
});

test('a caption waits for its figures, writes them in the reader’s language and a dash for none', () => {
  const p = { caption: '{part} of {whole}', caption_values: ['part', 'whole'] };
  assert.equal(captionText(p, undefined, 'en'), null, 'BRACES SHOWN BEFORE THE READ');
  assert.equal(captionText(p, { part: 1200, whole: 3400 }, 'en'), '1,200 of 3,400');
  assert.equal(captionText(p, { part: null, whole: 0 }, 'en'), '— of 0');
  const share = { caption: '{value} held, {delivery_mode__remote} remote ({part} of {whole})', caption_values: ['value', 'delivery_mode__remote', 'part', 'whole'], format: 'percent' };
  assert.equal(captionText(share, { value: 0.75, delivery_mode__remote: 0.5, part: 3, whole: 4 }, 'en'), '75% held, 50% remote (3 of 4)', 'A SHARE IN A CAPTION IS A FRACTION');
  assert.equal(captionText({ caption: 'This month' }, undefined, 'en'), 'This month');
});
