// Session reports (page.reports, page.report): the screens use only the pack's report commands, and what a role is
// offered follows the policies (managers read sections and write nothing). Rows' enabled state is the API's.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SIZE_CLASSES } from '@s4/schema';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const client = core.clients.find((c) => c.id === 'web-1')!;
const ROUTES = ['page.reports', 'page.report'];

function refs(doc: any, key: string): string[] {
  const out: string[] = [];
  const visit = (v: any) => {
    if (Array.isArray(v)) v.forEach(visit);
    else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) (k === key && typeof x === 'string' ? out.push(x) : visit(x));
  };
  visit(doc.root);
  return [...new Set(out)].sort();
}
const docFor = (roles: string[], route: string, size = 'expanded' as (typeof SIZE_CLASSES)[number]) => {
  const { bundle, errors } = bundleFor(TENANT);
  assert.deepEqual(errors, []);
  return compileScreen(bundle, { roles, size, client, locale: 'en', route }).doc as any;
};

test('every command on the report screens is a command the pack declares on report sections or scores', () => {
  const rc = core.records;
  for (const roles of [['tutor'], ['coordinator']])
    for (const route of ROUTES)
      for (const c of refs(docFor(roles, route), 'command')) {
        const [entity, name] = c.split('.');
        assert.ok(['report_section', 'report_score'].includes(entity), `${route}: ${c}`);
        assert.ok(name === 'update' ? rc[entity].update?.length : name in rc[entity].commands, `${c} is a blueprint command`);
      }
});

test('tutors and coordinators are offered the section commands; managers read and write nothing', () => {
  for (const roles of [['tutor'], ['coordinator']]) {
    const cmds = refs(docFor(roles, 'page.report'), 'command');
    for (const c of ['report_section.update', 'report_section.hand_in', 'report_section.approve', 'report_score.update']) assert.ok(cmds.includes(c), `${roles}: ${c}`);
  }
  for (const route of ROUTES) {
    const d = docFor(['manager'], route);
    assert.deepEqual(refs(d, 'command'), [], `${route}: no command for a manager`);
    assert.ok(refs(d, 'query').includes(route === 'page.reports' ? 'q.report_sections.list' : 'q.report_section.one'), 'the manager still reads');
  }
});
