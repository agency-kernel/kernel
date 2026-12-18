// G40: `page-header@1` fills its title's placeholders from one bound row ("Hello, {first_name}" from the person's own
// record) with a fallback title while that row is absent, refused or missing a value.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { DocNode, ScreenDoc } from '@s4/schema';
import { compileScreen, walkDoc } from '@s4/compiler';
import { headerTitle } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const web = core.clients[0];
const greet = { title: 'Hello, {name}', title_fallback: 'Hello', title_from: { params: { name: 'first_name' } } };

test('G40: the title reads the bound row; the fallback shows while it is absent or empty', () => {
  assert.equal(headerTitle(greet, { first_name: 'Ada', can: {} }), 'Hello, Ada', 'G40 TITLE FILLED FROM THE ROW');
  assert.equal(headerTitle(greet, undefined), 'Hello', 'G40 FALLBACK WITHOUT A ROW');
  assert.equal(headerTitle(greet, { first_name: '  ', can: {} }), 'Hello', 'G40 FALLBACK FOR AN EMPTY VALUE');
  assert.equal(headerTitle({ title: 'Sessions' }, undefined), 'Sessions', 'a title without params is shown as written');
  assert.equal(headerTitle({ title: 'Hello, {name}', title_fallback: 'Hello' }, undefined), 'Hello', 'G40 FALLBACK WHEN THE BINDING WAS PRUNED');
});

/** Brightpath with a page whose header greets from `q.parties.learners` (the planner may read it). */
const withGreeting = (props: Record<string, unknown>) =>
  bundleFor('brightpath', (f: any) => {
    f.pages['page.desk'] = {
      format: 'ui/1',
      id: 'page.desk',
      route: '/desk',
      title: { t: 'nav.planning' },
      layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'head', block: 'page-header@1', props }] },
    };
    f.navigation.items.push({ id: 'desk', label: { t: 'nav.planning' }, icon: 'calendar', route: 'page.desk' });
  });
const headerOf = (b: any, roles: string[]) => {
  const d = compileScreen(b, { roles, size: 'large', client: web, locale: 'en', route: 'page.desk' }).doc as ScreenDoc;
  let h: any;
  walkDoc(d.root, (n: DocNode) => n.type === 'block' && n.block === 'page-header@1' && (h = n));
  return h;
};

test('G40: a bound header compiles; the validator asks for a binding, a fallback and known fields', () => {
  const ok = withGreeting({ ...greet, title_from: { query: 'q.parties.learners', params: { name: 'display_name' } } });
  const codes = ok.errors.filter((e) => /page_header|unknown_field/.test(e.code));
  assert.deepEqual(codes, [], `G40 BOUND HEADER COMPILES: ${JSON.stringify(codes)}`);
  const h = headerOf(ok.bundle, ['planner']);
  assert.equal(h.props.title_from?.query, 'q.parties.learners', 'the planner may read the list: the binding stays');
  const bad = withGreeting({ title: 'Hello, {name}', title_from: { params: { name: 'nickname' } } }).errors.map((e) => e.code);
  assert.ok(bad.includes('ui.page_header.title_from_unbound'), `G40 TITLE_FROM NEEDS A BINDING: ${bad}`);
  assert.ok(bad.includes('ui.page_header.title_fallback_missing'), `G40 PARAMS NEED A FALLBACK: ${bad}`);
  const unbound = withGreeting({ title: 'Welcome', title_fallback: 'Hello' }).errors.map((e) => e.code);
  assert.ok(unbound.includes('ui.page_header.title_fallback_unbound'), `G40 A FALLBACK NEEDS A BINDING: ${unbound}`);
  const plain = withGreeting({ title: 'Welcome' }).errors.filter((e) => /page_header/.test(e.code));
  assert.deepEqual(plain, [], 'a plain header compiles');
  const field = withGreeting({ ...greet, title_from: { query: 'q.parties.learners', params: { name: 'nickname' } } }).errors;
  assert.ok(field.some((e) => e.code === 'ui.ref.unknown_field' && e.params.field === 'nickname'), `G40 PARAM FIELD CHECKED: ${JSON.stringify(field)}`);
});

test('G40: a principal who may not read the bound query keeps the header, without the binding', () => {
  const b = withGreeting({ ...greet, title_from: { query: 'q.parties.learners', params: { name: 'display_name' } } }).bundle;
  const h = headerOf(b, ['tutor']);
  assert.ok(h, 'G40 HEADER KEPT WHEN ITS READ IS REFUSED');
  assert.equal(h.props.title_from, undefined, 'G40 REFUSED BINDING DROPPED ALONE');
  assert.equal(headerTitle(h.props, undefined), 'Hello', 'the fallback title shows');
});
