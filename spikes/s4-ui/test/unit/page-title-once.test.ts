// G-PCC-PW9: every page showed its title twice, the shell's h1 and then the page's own page-header@1. A page that
// opens with its header names itself there: the shell leaves out its title, and that header is the level-1 heading.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { DocNode, ScreenDoc } from '@s4/schema';
import { compileScreen } from '@s4/compiler';
import { openingHeader } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const web = core.clients[0];
const head = (extra: Record<string, unknown> = {}): DocNode => ({ type: 'block', id: 'head', block: 'page-header@1', props: { title: 'Desk' }, actions: [], ...extra }) as DocNode;
const notice: DocNode = { type: 'block', id: 'note', block: 'notice@1', props: {}, actions: [] } as DocNode;
const stack = (...children: DocNode[]): DocNode => ({ type: 'stack', id: 'root', gap: 2, children }) as DocNode;

test('G-PCC-PW9 a page that opens with its page-header@1 names itself there, once', () => {
  assert.equal(openingHeader(stack(head(), notice)), 'head', 'PW9: THE OPENING HEADER NAMES THE PAGE');
  assert.equal(openingHeader(stack(stack(head()))), 'head', 'through nested stacks');
  assert.equal(openingHeader({ type: 'grid', id: 'g', gap: 2, children: [{ ...head(), span: 12 }] } as DocNode), 'head', 'through a grid');
  assert.equal(openingHeader({ type: 'region', id: 'r', label: 'Main', children: [head()] } as DocNode), 'head', 'through a plain region');
  assert.equal(openingHeader({ type: 'split', id: 's', ratio: [2, 1], labels: { primary: 'a', secondary: 'b' }, primary: [head()], secondary: [] } as DocNode), 'head', "through a split's primary side");
});

test('G-PCC-PW9 the shell keeps its title when no header opens the page', () => {
  assert.equal(openingHeader(stack(notice, head())), undefined, 'PW9: A HEADER AFTER OTHER CONTENT DOES NOT NAME THE PAGE');
  assert.equal(openingHeader(stack()), undefined, 'an empty page keeps the shell title');
  assert.equal(openingHeader(stack(head({ show_if: 'x' }))), undefined, 'PW9: A HEADER THAT MAY HIDE LEAVES THE SHELL TITLE');
  assert.equal(openingHeader({ type: 'region', id: 'r', label: 'More', drawer: { open_on: 'x', close: {} }, children: [head()] } as any), undefined, 'a header in a drawer does not name the page');
  assert.equal(openingHeader({ type: 'tabs', id: 't', tabs: [{ id: 'a', label: 'A', children: [head()] }] } as DocNode), undefined, 'a header inside tabs does not name the page');
  assert.equal(openingHeader({ type: 'split', id: 's', ratio: [2, 1], labels: { primary: 'a', secondary: 'b' }, primary: [notice], secondary: [head()] } as DocNode), undefined, "a header on a split's secondary side does not");
});

test('G-PCC-PW9 a compiled page that opens with its header: the shell title gives way', () => {
  const b = bundleFor('brightpath', (f: any) => {
    f.pages['page.desk'] = { format: 'ui/1', id: 'page.desk', route: '/desk', title: { t: 'nav.planning' },
      layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'head', block: 'page-header@1', props: { title: 'Desk' } }] } };
    f.navigation.items.push({ id: 'desk', label: { t: 'nav.planning' }, icon: 'calendar', route: 'page.desk' });
  });
  const doc = compileScreen(b.bundle, { roles: ['planner'], size: 'large', client: web, locale: 'en', route: 'page.desk' } as any).doc as ScreenDoc;
  assert.equal(openingHeader(doc.root), 'head', 'PW9: THE COMPILED PAGE OPENS WITH ITS HEADER');
  const home = compileScreen(b.bundle, { roles: ['planner'], size: 'large', client: web, locale: 'en', route: 'page.home' } as any).doc as ScreenDoc;
  assert.ok(home.title, 'another page keeps a title for the shell');
});
