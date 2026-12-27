// k-query-context-args (G108, what was left): a page's query args read the shell's context, `context.mode`, the mode the
// shell's mode switch marks current. Checked at compile time; read by the host into the page scope (web and native).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { contextArgs } from '@s4/compiler';
import { contextMode, evalArgs, keepMode, SHELL_MODE_SWITCH } from '@s4/runtime';
import { bundleFor } from './helpers.ts';

const SWITCH = {
  label: 'Mode',
  options: [
    { id: 'online', label: 'Online', route: 'page.sessions' },
    { id: 'in_person', label: 'In person', route: 'page.calendar' },
  ],
};
const codes = (e: { code: string; params?: any }[]) => e.filter((x) => /context|reserved|audience/.test(x.code)).map((x) => `${x.code} ${x.params?.key ?? x.params?.source ?? ''}`.trim());
/** oakridge with the shell's switch and the learners page's data entry reading `arg`. */
const withArg = (arg: string, sw: any = SWITCH, name = 'kpis') =>
  bundleFor('oakridge-tutoring', (f: any) => {
    if (sw) f.navigation.mode_switch = structuredClone(sw);
    const data = f.pages['page.learners'].data;
    data[name] = { ...data.kpis, args: { ...(data.kpis.args ?? {}), mode: arg } };
    if (name !== 'kpis') delete data.kpis;
  }).errors;

test('k-query-context-args: context.mode in a query arg compiles with a shell mode switch', () => {
  assert.deepEqual(codes(withArg('context.mode')), [], 'CONTEXT MODE IS READABLE IN A QUERY ARG');
});

test('k-query-context-args: the compiler refuses what the context cannot give', () => {
  assert.deepEqual(codes(withArg('context.site')), ['ui.binding.unknown_context .site'], 'CONTEXT READS ONLY ITS OWN KEYS');
  assert.deepEqual(codes(withArg('context.mode', null)), ['ui.binding.no_mode_context'], 'NO MODE WITHOUT A MODE SWITCH');
  const noId = { ...SWITCH, options: [SWITCH.options[0], { label: 'Other', route: 'page.calendar' }] };
  assert.deepEqual(codes(withArg('context.mode', noId)), ['ui.binding.no_mode_context'], 'every option needs an id');
  assert.deepEqual(codes(withArg("context.mode == 'online' ? 'a' : 'b'", null)), ['ui.binding.no_mode_context'], 'inside an expression too');
  assert.deepEqual(codes(withArg("'context.mode'", null)), [], 'a quoted literal is no read');
  assert.deepEqual(codes(withArg('params.context.mode', null)), [], 'nor a path under another root');
  assert.deepEqual(codes(withArg('"x"', SWITCH, 'context')), ['ui.page.data_reserved_name context'], 'A DATA ENTRY MAY NOT BE NAMED CONTEXT');
  // pre-review F1: what would read nothing, or step around this check
  for (const [arg, key] of [['context.modeType', '.modeType'], ['context.Mode', '.Mode'], ['context.mode.id', '.mode.id'], ['context', 'context'], ["context['mode']", '[""]'], ['context .mode', '.mode']] as const)
    assert.deepEqual(codes(withArg(arg)), key === '.mode' ? [] : [`ui.binding.unknown_context ${key}`], `ONLY CONTEXT.MODE EXACTLY: ${arg}`);
  // pre-review F6: a literal inside an expression is no read
  assert.deepEqual(codes(withArg("params.q == 'context.x' ? 'a' : 'b'")), [], 'a literal in an expression is no read');
});

test('k-query-context-args: every args map of a page is read (blocks, sources, actions)', () => {
  const page = { layout: { type: 'stack', children: [{ type: 'block', props: { args: { m: 'context.x' }, sources: { s: { query: 'q', args: { m: 'context.y' } } } }, actions: [{ route: 'page.a', args: { m: 'context.z' } }] }] } };
  assert.deepEqual(contextArgs('page.x', page, { mode_switch: SWITCH }).map((r) => r.params.key), ['.x', '.y', '.z']);
});

test('k-query-context-args: the mode the switch marks is the scope’s context.mode', () => {
  const nav = { mode_switch: SWITCH, items: [{ route: 'page.media', contexts: [] }] };
  const scope = { params: {} };
  // pre-review F3: until a mode is chosen, a page of no mode has none, and an empty arg is not sent (every mode)
  assert.equal(contextMode(nav, 'page.media', scope), '', 'NO MODE BEFORE ONE IS CHOSEN');
  assert.equal(contextMode(nav, 'page.calendar', scope), 'in_person', 'the open route’s own option');
  keepMode(SHELL_MODE_SWITCH, 'online');
  assert.equal(contextMode(nav, 'page.media', scope), 'online', 'A PAGE OF NO MODE READS THE MODE LAST CHOSEN');
  keepMode(SHELL_MODE_SWITCH, 'in_person');
  assert.equal(contextMode(nav, 'page.media', scope), 'in_person');
  assert.equal(contextMode(undefined, 'page.media', scope), '', 'no switch, no mode');
  assert.deepEqual(evalArgs({ audience_mode: 'context.mode' }, { ...scope, context: { mode: 'online' } }), { audience_mode: 'online' });
});

test('k-query-context-args: a query’s own args are sent as written, so the context there is refused', () => {
  const e = bundleFor('oakridge-tutoring', (f: any) => {
    f.navigation.mode_switch = structuredClone(SWITCH);
    const q = Object.values<any>(f.tenant.queries).find((x) => x.entity === 'learner' && (x.kind ?? 'list') === 'list');
    q.args = { ...(q.args ?? {}), audience_mode: 'context.mode' };
  }).errors;
  assert.deepEqual(e.filter((x) => x.code === 'ui.query.fixed_context').map((x) => x.params.field), ['audience_mode'], 'A QUERY’S OWN ARGS NEVER READ THE CONTEXT');
});

// pre-review F2: a rule or the navigation reading the context would be decided without it
test('k-query-context-args: the context is read in a page’s args only', () => {
  const ruled = bundleFor('oakridge-tutoring', (f: any) => {
    f.navigation.mode_switch = structuredClone(SWITCH);
    f.pages['page.learners'].layout.children.find((n: any) => n.id === 'list').show_if = "context.mode == 'online'";
  }).errors;
  assert.deepEqual(ruled.filter((x) => x.code === 'ui.binding.context_outside_args').length, 1, 'A RULE NEVER READS THE CONTEXT');
  const navved = bundleFor('oakridge-tutoring', (f: any) => {
    f.navigation.mode_switch = structuredClone(SWITCH);
    f.navigation.items[0].args = { x: 'context.mode' };
  }).errors;
  assert.deepEqual(navved.filter((x) => x.code === 'ui.binding.context_outside_args').map((x) => x.params.where), ['navigation'], 'THE NAVIGATION NEVER READS THE CONTEXT');
});

// pre-review F4: the server refuses audience_mode without audience
test('k-query-context-args: audience_mode goes with audience', () => {
  const page = (args: Record<string, string>, qargs: Record<string, string> = {}) => contextArgs('page.x', { data: { d: { query: 'q.x', args } } }, { mode_switch: SWITCH }, { 'q.x': { args: qargs } });
  assert.deepEqual(page({ audience_mode: 'context.mode' }).map((r) => r.code), ['ui.query.mode_needs_audience'], 'AUDIENCE MODE NEEDS AUDIENCE');
  assert.deepEqual(page({ audience_mode: 'context.mode', audience: "'me'" }), []);
  assert.deepEqual(page({ audience_mode: 'context.mode' }, { audience: 'me' }), [], 'or the query’s own audience');
});
