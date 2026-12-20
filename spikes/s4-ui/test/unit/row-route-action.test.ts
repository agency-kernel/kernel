// G-PCB-16: a table's row actions take a route action (open the row's record, such as its drawer) beside commands and
// calls, with the same `icon` and `tone` as a command (G-THEME-16): the document keeps them, an icon link needs a label
// (its accessible name), and a route the reader may not open is dropped like any other.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { TableProps } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;
const VIEW = { route: 'page.learners', args: { id: 'row.id' }, label: 'View', icon: 'eye', tone: 'primary' };

const withRowActions = (extra: any[]) =>
  bundleFor(TENANT, (f: any) => {
    const visit = (n: any) => {
      if (n?.id === 'list') n.props.row_actions = [...(n.props.row_actions ?? []), ...extra];
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(f.pages['page.learners'].layout);
  });
const rowActions = (b: any) => {
  const { doc } = compileScreen(b.bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route: 'page.learners' });
  let acts: any[] = [];
  walkDoc((doc as any).root, (n: any) => n.type === 'block' && n.id === 'list' && (acts = n.props.row_actions));
  return acts;
};

test('G-PCB-16 table@2 row actions take a route action with an icon and a tone', () => {
  const props = { query: 'q.x', columns: ['a'], row_actions: [VIEW] };
  assert.ok(TableProps.safeParse(props).success, 'G-PCB-16: A ROW ACTION MAY BE A ROUTE');
  assert.equal(TableProps.safeParse({ ...props, row_actions: [{ ...VIEW, colour: 'red' }] }).success, false, 'still a closed shape');
  const b = withRowActions([VIEW]);
  assert.deepEqual(b.errors, []);
  const view = rowActions(b).find((a) => a.kind === 'route');
  assert.deepEqual(view, { kind: 'route', route: 'page.learners', args: { id: 'row.id' }, label: 'View', icon: 'eye', tone: 'primary' }, 'G-PCB-16: THE ROUTE ACTION KEEPS ITS ICON AND TONE');
});

test('G-PCB-16 an icon route action needs a label; a route the reader may not open is dropped', () => {
  const { label: _, ...unnamed } = VIEW;
  const b = withRowActions([unnamed]);
  assert.ok(
    b.errors.some((e: any) => e.code === 'ui.action.icon_needs_label'),
    'G-PCB-16: AN ICON LINK WITHOUT A LABEL IS REFUSED',
  );
  // a manager may not open page.sessions (oakridge): the action is not offered
  const acts = rowActions(withRowActions([{ ...VIEW, route: 'page.sessions' }]));
  assert.equal(acts.filter((a) => a.kind === 'route').length, 0);
});
