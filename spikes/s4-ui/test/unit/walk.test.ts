// The one generic walk (schema/src/walk.ts) as the compiler uses it: page headers (`page-header@1`), drawers and
// navigation are pruned by the schema's reference roles like block props, and a page is worth linking when its header
// still offers something the principal may use.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { DocNode, ScreenDoc } from '@s4/schema';
import { compileScreen, walkDoc } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const web = core.clients[0];
const doc = (b: any, roles: string[], route: string) => compileScreen(b, { roles, size: 'large', client: web, locale: 'en', route }).doc as ScreenDoc;
const headerOf = (d: ScreenDoc) => {
  let h: any;
  walkDoc(d.root, (n: DocNode) => n.type === 'block' && n.block === 'page-header@1' && (h = n));
  return h;
};

/** Brightpath with a page that shows only a notice and a page header whose actions are a command (`invoice.send`,
 *  finance only) and a page link (planning, planners only); its subtitle is a translated label. */
function withHeaderPage() {
  return bundleFor('brightpath', (f: any) => {
    f.pages['page.desk'] = {
      format: 'ui/1',
      id: 'page.desk',
      route: '/desk',
      title: { t: 'nav.planning' },
      layout: {
        type: 'stack',
        id: 'root',
        children: [
          {
            type: 'block',
            id: 'head',
            block: 'page-header@1',
            props: { title: { t: 'nav.planning' }, subtitle: { t: 'nav.learners' }, icon: 'users' },
            actions: [{ command: 'invoice.send', label: { t: 'nav.invoices' } }, { route: 'page.planning' }],
          },
          { type: 'block', id: 'hello', block: 'notice@1', props: { label: { t: 'nav.planning' } } },
        ],
      },
    };
    f.navigation.items.push({ id: 'desk', label: { t: 'nav.planning' }, icon: 'users', route: 'page.desk' });
  });
}

test('a page header with a translated subtitle validates (G102) and compiles with its labels localised', () => {
  const { bundle, errors } = withHeaderPage();
  assert.deepEqual(errors, [], 'a labelled subtitle on a page header is not read as detail fields');
  const h = headerOf(doc(bundle, ['finance'], 'page.desk'));
  const en = bundle.strings.en;
  assert.deepEqual([h.props.title, h.props.subtitle, h.props.icon], [en['nav.planning'], en['nav.learners'], 'users']);
});

test('page header actions are pruned per principal and their labels localised', () => {
  const { bundle } = withHeaderPage();
  const en = bundle.strings.en;
  const finance = headerOf(doc(bundle, ['finance'], 'page.desk'));
  assert.deepEqual(finance.actions.map((a: any) => (a.kind === 'command' ? a.command : a.route)), ['invoice.send'], 'finance: the command, not a page it may not open');
  assert.equal(finance.actions[0].label, en['nav.invoices']);
  const planner = headerOf(doc(bundle, ['planner'], 'page.desk'));
  assert.deepEqual(planner.actions.map((a: any) => a.kind), ['route'], 'planner: the page link, not the command');
});

test('a page whose only usable part is a header action is worth linking, and only to whom may use it', () => {
  const { bundle } = withHeaderPage();
  const navOf = (roles: string[]) => doc(bundle, roles, 'page.planning').nav.items.map((i) => i.id);
  assert.ok(navOf(['finance']).includes('desk'), 'finance may send invoices from the header: the page is linked');
  assert.ok(!navOf(['tutor']).includes('desk'), 'a tutor may use nothing on it: no link');
});

test('a drawer whose close route the principal may not open is not sent; a nav item behind a refused query is gone', () => {
  const { bundle, errors } = bundleFor('brightpath', (f: any) => {
    const region = f.pages['page.planning'].layout.children[0];
    region.drawer = { open_on: 'id', close: { route: 'page.invoices' } };
    f.navigation.items.push({ id: 'gated', label: { t: 'nav.planning' }, icon: 'users', route: 'page.planning', requires_query: 'q.invoices.list' });
  });
  assert.deepEqual(errors, []);
  const planner = doc(bundle, ['planner'], 'page.planning');
  const region = (planner.root as any).children.find((c: any) => c.id === 'filters_col');
  assert.equal(region.drawer, undefined, 'planner may not open invoices: no drawer close to it');
  assert.ok(!planner.nav.items.some((i) => i.id === 'gated'), 'planner may not read invoices: the gated item is gone');
  const both = doc(bundle, ['planner', 'finance'], 'page.planning');
  assert.equal((both.root as any).children.find((c: any) => c.id === 'filters_col').drawer.close.route, 'page.invoices');
  assert.ok(both.nav.items.some((i) => i.id === 'gated'));
});

test('navigation items are limited per role set after pruning, not over the configured list', () => {
  // 20 configured items, the tutor sees 16 of them in two groups: 4 entries in a sidebar, 4 tabs and "More" on a phone
  const tutorOnly = (i: number, group?: string) => ({ id: `w${i}`, label: { t: 'nav.my_week' }, icon: 'calendar', route: 'page.my_week', ...(group ? { group } : {}) });
  const fine = bundleFor('brightpath', (f: any) => {
    f.navigation.groups.push({ id: 'week', label: { t: 'nav.my_week' } }, { id: 'week2', label: { t: 'nav.my_week' } });
    f.navigation.items.push(...[1, 2, 3, 4, 5, 6, 7].map((i) => tutorOnly(i, 'week')), ...[8, 9, 10, 11, 12, 13, 14].map((i) => tutorOnly(i, 'week2')));
  }).errors.filter((e) => /nav_(group_)?items/.test(e.code));
  assert.deepEqual(fine, [], `a long menu on a phone compiles: "More" takes the overflow: ${JSON.stringify(fine)}`);
  const flat = bundleFor('brightpath', (f: any) => f.navigation.items.push(...Array.from({ length: 15 }, (_, i) => tutorOnly(i)))).errors.filter((e) => e.code === 'ui.limit.nav_items');
  assert.ok(flat.some((e) => e.params.roles === 'tutor' && e.params.pattern === 'bottom-tabs' && e.params.list === 'more' && e.params.count === '13'), `the tutor's "More" holds 13 entries: ${JSON.stringify(flat)}`);
  // only the declared role sets that see too many are named: the tutor's alone (no declared set holds every role)
  assert.deepEqual([...new Set(flat.map((e) => e.params.roles))].sort(), ['tutor']);
});

test('G133: the file holds more than 40 items when each role set sees few; a role set that sees too many is still limited', () => {
  // 42 configured items in six groups of seven: 14 only the tutor sees, 14 only the planner sees, 14 only finance
  // sees. Each declared role set sees at most four groups: within the per-pattern limits, so the file compiles
  const route: Record<string, string> = { t: 'page.my_week', p: 'page.planning', f: 'page.invoices' };
  const items = (f: any) => {
    for (const k of ['t', 'p', 'f']) {
      for (const g of [1, 2]) {
        f.navigation.groups.push({ id: `${k}g${g}`, label: { t: 'nav.my_week' } });
        f.navigation.items.push(...Array.from({ length: 7 }, (_, i) => ({ id: `${k}${g}_${i}`, label: { t: 'nav.my_week' }, icon: 'calendar', route: route[k], group: `${k}g${g}` })));
      }
    }
  };
  const many = bundleFor('brightpath', items);
  assert.ok(many.bundle.files.navigation.items.length > 40, `the file holds ${many.bundle.files.navigation.items.length} items`);
  const refused = many.errors.filter((e) => /nav|schema/.test(e.code));
  assert.deepEqual(refused, [], `G133 FILE OVER 40 ITEMS COMPILES: ${JSON.stringify(refused)}`);
  // the limit still applies per role set after pruning: 13 ungrouped tutor items are too many on the tutor's phone
  const over = bundleFor('brightpath', (f: any) => { items(f); f.navigation.items.push(...Array.from({ length: 13 }, (_, i) => ({ id: `x${i}`, label: { t: 'nav.my_week' }, icon: 'calendar', route: 'page.my_week' }))); })
    .errors.filter((e) => e.code === 'ui.limit.nav_items');
  assert.ok(over.some((e) => e.params.roles === 'tutor'), `G133 ONE ROLE SET OVER ITS LIMIT IS REFUSED: ${JSON.stringify(over)}`);
});

test('G31: two disjoint role sets of seven items each compile; a declared set holding both is limited', () => {
  // 14 configured items: 7 only the tutor sees, 7 only the planner sees. Brightpath declares [planner], [tutor],
  // [finance] and [planner, finance]: no set holds the tutor and the planner together, so each sees one menu of its own
  const items = (f: any) => f.navigation.items.push(
    ...Array.from({ length: 7 }, (_, i) => ({ id: `t${i}`, label: { t: 'nav.my_week' }, icon: 'calendar', route: 'page.my_week' })),
    ...Array.from({ length: 7 }, (_, i) => ({ id: `p${i}`, label: { t: 'nav.planning' }, icon: 'calendar', route: 'page.planning' })));
  const disjoint = bundleFor('brightpath', items).errors.filter((e) => /nav_(group_)?items/.test(e.code));
  assert.deepEqual(disjoint, [], `two disjoint role sets of seven items each compile: ${JSON.stringify(disjoint)}`);
  // once a declared set holds both roles, that person sees all fourteen and the limit names that set
  const joint = bundleFor('brightpath', (f: any) => { items(f); f.tenant.role_sets.push(['planner', 'tutor']); }).errors.filter((e) => e.code === 'ui.limit.nav_items');
  assert.ok(joint.length > 0 && joint.every((e) => e.params.roles === 'planner+tutor'), `the declared set holding both is limited, and only it: ${JSON.stringify(joint)}`);
});

test('in a sidebar a group counts as one top-level entry; a group holds at most 12 items', () => {
  // 13 items the planner sees at large (sidebar), 12 of them in one group: 2 top-level entries, valid
  const grouped = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `g${i}`, label: { t: 'nav.planning' }, icon: 'calendar', route: 'page.planning', group: 'setup', show_if: "client.form != 'phone'" }));
  const ok = bundleFor('brightpath', (f: any) => f.navigation.items.push(...grouped(10))).errors.filter((e) => /nav_(group_)?items/.test(e.code));
  assert.deepEqual(ok, [], `a long group is one entry: ${JSON.stringify(ok)}`);
  const over = bundleFor('brightpath', (f: any) => f.navigation.items.push(...grouped(12))).errors.filter((e) => e.code === 'ui.limit.nav_group_items');
  assert.ok(over.some((e) => e.params.group === 'setup' && e.params.pattern === 'sidebar'), `13 items in one group: ${JSON.stringify(over)}`);
  // 13 ungrouped entries in a sidebar are too many
  const flat = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `f${i}`, label: { t: 'nav.planning' }, icon: 'calendar', route: 'page.planning', show_if: "client.form == 'desktop'" }));
  const side = bundleFor('brightpath', (f: any) => f.navigation.items.push(...flat(10))).errors.filter((e) => e.code === 'ui.limit.nav_items');
  assert.ok(side.some((e) => e.params.pattern === 'sidebar' && e.params.roles === 'planner'), `the planner sees 13 top-level entries in the sidebar: ${JSON.stringify(side)}`);
});

/** Brightpath with a page that shows only a notice whose reason params are named like references (f0a #10): a module
 *  route under `call`, a command under `command`, a route under `route`. Params are a free-key map (the `map` role):
 *  names and values shown in the text, never references. */
function withReasonParamsPage() {
  return bundleFor('brightpath', (f: any) => {
    f.pages['page.notes'] = {
      format: 'ui/1',
      id: 'page.notes',
      route: '/notes',
      title: { t: 'nav.planning' },
      layout: {
        type: 'stack',
        id: 'root',
        children: [{ type: 'block', id: 'why', block: 'notice@1', props: { label: { t: 'nav.planning' }, reason: { code: 'x.y', params: { call: 'occurrences.edit', command: 'invoice.void', query: 'q.invoices.list' } } } }],
      },
    };
    f.navigation.items.push({ id: 'notes', label: { t: 'nav.planning' }, icon: 'users', route: 'page.notes' });
  });
}

test('reason params named like references are no references: no module route, no command label, no nav link (f0a #10)', () => {
  const { bundle, errors } = withReasonParamsPage();
  assert.deepEqual(errors, [], 'reason params are free names: nothing to check against the refs');
  for (const roles of [['tutor'], ['planner'], ['finance']]) {
    const d = doc(bundle, roles, 'page.notes');
    const notice = (d.root as any).children.find((c: any) => c.id === 'why');
    assert.deepEqual(notice.props.reason.params, { call: 'occurrences.edit', command: 'invoice.void', query: 'q.invoices.list' }, 'the params reach the notice as they are');
    assert.equal(d.calls?.['occurrences.edit'], undefined, `${roles}: a reason param is not a module route the document posts to`);
    assert.deepEqual(Object.keys(d.strings).filter((k) => k.startsWith('call.') || k.startsWith('command.')), [], `${roles}: no command or module route labels`);
    const nav = doc(bundle, roles, 'page.planning');
    assert.ok(![...nav.nav.items, ...nav.nav.more].some((i) => i.id === 'notes'), `${roles}: a page with nothing usable is not linked`);
  }
});

test('a records form that loses a required ref field to a refused picker is not sent; an optional one only loses the field (f0a #10 SHOULD)', async () => {
  const { Compiler } = await import('@s4/compiler');
  const { bundle } = bundleFor('oakridge-tutoring');
  const formNode = (id: string): any => {
    let hit: any;
    const visit = (x: any): void => {
      if (hit || !x || typeof x !== 'object') return;
      if (Array.isArray(x)) return x.forEach(visit);
      if (x.id === id) hit = x;
      else Object.values(x).forEach(visit);
    };
    visit(bundle.pages['page.learners']);
    return structuredClone(hit);
  };
  // a manager who may create learners but not search org units (site_id: a required ref) or cohorts (group_id: optional)
  const manager = (refused: string) => {
    const c: any = new Compiler(bundle, { roles: ['manager'], size: 'large', client: web, locale: 'en' });
    const can = c.canQuery.bind(c);
    c.canQuery = (q: string) => q !== refused && can(q);
    c.page = bundle.pages['page.learners'];
    return c;
  };
  const form = formNode('new_form');
  assert.ok(manager('q.none').block(structuredClone(form), {}), 'with every picker: the form is sent');
  assert.equal(manager('q.org_units.list').block(structuredClone(form), {}), null, 'a required ref field without its picker: no form');
  const optional = structuredClone(form);
  optional.props.layout[0].fields.push({ field: 'group_id', picker: { query: 'q.cohorts.list' } });
  const out: any = manager('q.cohorts.list').block(optional, {});
  assert.ok(out, 'an optional ref field without its picker: the form is sent');
  assert.ok(!out.props.layout.flatMap((g: any) => g.fields).some((f: any) => f?.field === 'group_id'), 'without that field');
});
