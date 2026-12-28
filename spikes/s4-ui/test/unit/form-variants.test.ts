// One form, several variants (ADR 011 `applies_when` on a form's group and field): each reader gets the fields meant
// for them, the pack is refused when a role that may send the form would lack a field it needs.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { layoutFor, variantFor } from '@s4/schema';
import { targetProblems } from '../../compiler/src/form-targets.ts';
import { needsOf } from '../../compiler/src/load.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const IDENTITY = { fields: ['first_name', 'last_name', { field: 'site_id', picker: { query: 'q.org_units.list' } }, 'level', 'mode'] };
/** The learners page with one form of `props`; a coordinator may create a learner too. */
function bundle(layout: any[], props: any = {}) {
  return bundleFor(TENANT, (f: any) => {
    f.cedar.roles.coordinator.commands = [...f.cedar.roles.coordinator.commands, 'learner.create'];
    f.cedar.roles.coordinator.queries = [...new Set([...f.cedar.roles.coordinator.queries, 'q.org_units.list'])];
    f.pages['page.learners'] = {
      format: 'ui/1', id: 'page.learners', route: '/learners', title: { t: 'title.new' }, params: { ...f.pages['page.learners'].params, note: { type: 'string' }, mail: { type: 'string' } },
      layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'one', block: 'form@2', props: { entity: 'learner', mode: 'create', command: 'learner.create', title: { t: 'title.new' }, layout, ...props } }] },
    };
  });
}
const codes = (b: any) => b.errors.filter((e: any) => /target|schema/.test(e.code)).map((e: any) => [e.code, e.params.field ?? e.params.value, e.params.role, e.params.platform].filter(Boolean).join(' '));
function form(b: any, roles: string[], platform = 'web', opts: any = {}, id?: string) {
  const client = core.clients.find((c: any) => (id ? c.id === id : c.platform === platform && c.blocks.includes('form@2')))!;
  const doc: any = compileScreen(b.bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.learners' }, opts).doc;
  const find = (n: any): any => (n?.id === 'one' ? n : (n?.children ?? []).map(find).find(Boolean));
  return find(doc.root);
}
const fields = (n: any) => n.props.layout.map((g: any) => g.fields.map((f: any) => (typeof f === 'string' ? f : f.field)));

test('each reader gets their variant of the one form', () => {
  const b = bundle([
    IDENTITY,
    { applies_when: { audience: 'manager' }, fields: ['email', { field: 'birth_date', applies_when: { platform: 'web' } }] },
    { fields: [{ field: 'notes', applies_when: { audience: ['manager', 'coordinator'] } }] },
  ]);
  assert.deepEqual(codes(b), []);
  const base = ['first_name', 'last_name', 'site_id', 'level', 'mode'];
  assert.deepEqual(fields(form(b, ['coordinator'])), [base], 'FORM VARIANT AUDIENCE: a group meant for another role was sent');
  assert.deepEqual(fields(form(b, ['manager'])), [base, ['email', 'birth_date']]);
  assert.deepEqual(fields(form(b, ['manager', 'coordinator'])), [base, ['email', 'birth_date'], ['notes']], 'holding both roles is enough');
  assert.deepEqual(fields(form(b, ['manager'], 'ios')), [base, ['email']], 'FORM VARIANT PLATFORM: a field for the web was sent to a phone');
  assert.ok(!JSON.stringify(form(b, ['manager'])).includes('applies_when'), 'the targets themselves are not sent');
  assert.deepEqual(fields(form(b, ['coordinator'], 'web', { stripPresentationRules: true })).flat().length, 8, 'a target is a presentation rule: access alone decides without it');
});

test('a field needs its own targets and its group’s', () => {
  const l = [{ applies_when: { audience: 'manager' }, fields: [{ field: 'a', applies_when: { platform: 'web' as const } }] }];
  const at = (role: string, platform: 'web' | 'mobile') => layoutFor(l, { roles: [role], platform }).length;
  const two = [{ applies_when: { audience: ['manager', 'tutor'] }, fields: ['a'] }];
  assert.deepEqual([layoutFor(two, { roles: ['tutor'], platform: 'web' }).length, layoutFor(two, { roles: ['tutor', 'manager'], platform: 'web' }).length], [0, 1], 'FORM VARIANT ALL ROLES: one of the roles listed was enough');
  assert.deepEqual([at('manager', 'web'), at('manager', 'mobile'), at('tutor', 'web')], [1, 0, 0], 'FORM VARIANT BOTH: a field was sent on one of its two targets');
});

test('a hint about a field of another variant goes with it', () => {
  const l = [{ fields: [{ field: 'why', applies_when: { audience: 'manager' } }, { field: 'detail', required_if: { field: 'why', equals: 'x' } }] }];
  assert.deepEqual(layoutFor(l, { roles: ['tutor'], platform: 'web' }), [{ fields: [{ field: 'detail' }] }], 'FORM VARIANT HINT: the form of this reader is refused by the schema');
});

test('a role that may send the form never lacks a field it needs', () => {
  const only = (field: any, t: any) => [{ fields: IDENTITY.fields.map((f: any) => ((typeof f === 'string' ? f : f.field) === field ? { ...(typeof f === 'string' ? { field: f } : f), applies_when: t } : f)) }];
  assert.deepEqual(
    codes(bundle(only('last_name', { audience: 'manager' }))),
    ['ui.form.target_hides_needed last_name coordinator web', 'ui.form.target_hides_needed last_name coordinator mobile'],
    'FORM VARIANT NEEDED: a role is left with a form it cannot send (a tutor, who may not create, is not named)',
  );
  assert.deepEqual(codes(bundle([{ applies_when: { platform: 'web' }, ...IDENTITY }])).filter((c: string) => !c.endsWith(' mobile')), [], 'the group’s targets count, on the platform that lacks it');
  assert.equal(codes(bundle([{ applies_when: { platform: 'web' }, ...IDENTITY }])).length > 0, true, 'FORM VARIANT NEEDED GROUP: a whole group of needed fields was hidden');
  assert.equal(codes(bundle(only('level', { audience: 'manager' }), { values: { level: '"grade_9"' } })).length, 2, 'FORM VARIANT PREFILLED NEEDED: the value goes with the field, so it is still lacking');
  assert.deepEqual(codes(bundle([IDENTITY, { fields: [{ field: 'notes', applies_when: { audience: 'manager' } }] }])), [], 'a field that may be empty');
  const twice = [{ fields: [...IDENTITY.fields.filter((f) => f !== 'level'), { field: 'level', applies_when: { audience: 'manager' } }, { field: 'level', span: 2, applies_when: { audience: 'coordinator' } }] }];
  assert.deepEqual(codes(bundle(twice)), [], 'two variants of one field, one for each role that sends the form');
});

test('a field or an input a form rule may require counts as needed', () => {
  const rc = core.records.learner;
  const before = rc.needs;
  try {
    rc.needs = { ...before, ruled: ['notes'] };
    const l = [IDENTITY, { fields: [{ field: 'notes', applies_when: { audience: 'manager' } }] }];
    assert.equal(codes(bundle(l)).length, 2, 'FORM VARIANT RULED: the server may ask for a field this reader never sees');
  } finally {
    rc.needs = before;
  }
  assert.deepEqual(core.records.engagement.needs.commands.change_referent.includes('referent_id'), true);
});

test('only what a screen knows can be named', () => {
  const at = (t: any) => bundle([IDENTITY, { applies_when: t, fields: ['notes'] }]).errors.length > 0;
  assert.deepEqual(codes(bundle([IDENTITY, { applies_when: { audience: 'nobody' }, fields: ['notes'] }])), ['ui.form.unknown_target nobody'], 'FORM VARIANT UNKNOWN: a role that does not exist hides a group from everybody');
  for (const t of [{}, { mode: 'remote' }, { programme: 'mentoring' }, { platform: 'ios' }, { audience: [] }, { audience: 'manager', mode: 'remote' }]) assert.equal(at(t), true, `accepted ${JSON.stringify(t)}`);
});

test('an app that has only the older form gets its variant too', () => {
  const b = bundle([IDENTITY, { applies_when: { audience: 'manager' }, fields: ['email'] }, { applies_when: { platform: 'web' }, fields: ['birth_date'] }]);
  const old = (roles: string[]) => {
    const n = form(b, roles, 'ios', {}, 'native-1.0');
    assert.equal(n.block, 'form@1');
    return fields(n).flat();
  };
  const base = ['first_name', 'last_name', 'site_id', 'level', 'mode'];
  assert.deepEqual(old(['coordinator']), base, 'FORM VARIANT OLD APP: a group meant for others was merged into the one group');
  assert.deepEqual(old(['manager']), [...base, 'email']);
});

test('a field laid out for two roles is asked once', () => {
  const l = [{ fields: ['a', { field: 'b', span: 2, applies_when: { audience: 'manager' } }] }, { fields: [{ field: 'b', applies_when: { audience: 'coordinator' } }] }];
  const both = layoutFor(l, { roles: ['manager', 'coordinator'], platform: 'web' });
  assert.deepEqual(both, [{ fields: ['a', { field: 'b', span: 2 }] }], 'FORM VARIANT ONCE: a person with both roles is asked the same field twice');
  assert.deepEqual(layoutFor(l, { roles: ['coordinator'], platform: 'web' }), [{ fields: ['a'] }, { fields: [{ field: 'b' }] }]);
});

test('a value of a field laid out for others is not sent', () => {
  const b = bundle([IDENTITY, { fields: [{ field: 'notes', applies_when: { audience: 'manager' } }] }], { values: { notes: 'params.note', email: 'params.mail' } });
  const values = (role: string) => form(b, [role]).props.values;
  assert.deepEqual(values('coordinator'), { email: 'params.mail' }, 'FORM VARIANT VALUE: someone sends a value they never see; one laid out for nobody is still sent');
  assert.deepEqual(values('manager'), { notes: 'params.note', email: 'params.mail' });
  assert.deepEqual(variantFor({ layout: [{ fields: ['a'] }] }, { roles: [], platform: 'web' }), { layout: [{ fields: ['a'] }] });
});

test('a form that stands in for a block the app lacks has variants too', () => {
  const props = { entity: 'learner', mode: 'create', command: 'learner.create', title: { t: 'title.new' }, layout: [IDENTITY, { applies_when: { audience: 'manager' }, fields: ['email'] }] };
  const b = bundle([IDENTITY]);
  Object.assign(b.bundle.pages['page.learners'].layout.children[0], { requires: { client: ['signature-pad@1'] }, fallback: { block: 'form@2', props } });
  const web = core.clients.find((c: any) => c.platform === 'web' && c.blocks.includes('form@2') && !c.blocks.includes('signature-pad@1'))!;
  assert.deepEqual(fields(form(b, ['coordinator'], 'web', {}, web.id)).flat().includes('email'), false, 'FORM VARIANT FALLBACK: a group meant for another role was sent');
  assert.deepEqual(fields(form(b, ['manager'], 'web', {}, web.id)).flat().includes('email'), true);
});

test('a form with nothing for a reader is not sent to them', () => {
  const b = bundle([{ applies_when: { audience: 'manager' }, fields: IDENTITY.fields }]);
  assert.equal(form(b, ['coordinator']), undefined, 'an empty form was sent');
  const client = core.clients.find((c: any) => c.id === 'web-1')!;
  const { compiler } = compileScreen(b.bundle, { roles: ['coordinator'], size: 'expanded', client, locale: 'en', route: 'page.learners' });
  assert.deepEqual(compiler!.pruned.filter((p) => p.node === 'one'), [{ node: 'one', reason: 'presentation' }], 'FORM VARIANT EMPTY: it is said to be broken, not meant for others');
  assert.ok(form(b, ['manager']));
});

test('what a form needs depends on what it does', () => {
  const files: any = { tenant: { roles: ['manager', 'tutor'] }, cedar: core && bundle([IDENTITY]).bundle.files.cedar };
  files.cedar = structuredClone(files.cedar);
  files.cedar.roles.manager.commands = [...files.cedar.roles.manager.commands, 'thing.create', 'thing.close'];
  files.cedar.roles.tutor.commands = [...files.cedar.roles.tutor.commands, 'thing.update'];
  const rc: any = { needs: { create: ['made'], ruled: ['ruled'], commands: { close: ['input'] } } };
  const layout = [{ applies_when: { platform: 'web' }, fields: ['made', 'ruled', 'input', 'free'] }];
  const lacks = (props: any, command?: string, contract = rc) => targetProblems(files, { entity: 'thing', layout, ...props }, 'n', contract, command).map((p: any) => `${p.params.role} ${p.params.field}`);
  assert.deepEqual(lacks({ mode: 'create' }), ['manager made', 'manager ruled'], 'FORM VARIANT CREATE NEEDS');
  assert.deepEqual(lacks({ mode: 'edit' }), ['tutor ruled'], 'FORM VARIANT EDIT NEEDS: an edit sends what changed, and is the update of whoever may update');
  assert.deepEqual(lacks({ mode: 'edit', command: 'thing.close' }, 'close'), ['manager ruled', 'manager input'], 'FORM VARIANT COMMAND NEEDS');
  assert.deepEqual([lacks({ mode: 'filter' }), lacks({ mode: 'create' }, undefined, null as any)], [[], []], 'FORM VARIANT FILTER: a filter form needs nothing');
});

test('what a blueprint needs is read from it', () => {
  const needs = needsOf({
    create: { fields: ['name', 'kind', 'note'] },
    fields: [{ name: 'name' }, { name: 'kind', default: 'x' }, { name: 'note', nullable: true }, { name: 'number' }],
    form_rules: [{ fields: ['why'], required: 'a == 1' }, { fields: ['shown'], visible: 'a == 1' }],
    commands: { close: { inputs: [{ name: 'reason', required: true }, { name: 'detail', required_when: {} }, { name: 'free' }], form_rules: [{ fields: ['extra'], required: true }] } },
  });
  assert.deepEqual(needs, { create: ['name'], ruled: ['why'], commands: { close: ['reason', 'detail', 'extra'] } }, 'FORM VARIANT BLUEPRINT NEEDS');
});

test('a command form is checked as its command', () => {
  const b = bundleFor(TENANT, (f: any) => {
    f.cedar.roles.manager.commands = [...new Set([...f.cedar.roles.manager.commands, 'engagement.change_referent'])];
    f.pages['page.learners'] = {
      format: 'ui/1', id: 'page.learners', route: '/learners', title: { t: 'title.new' }, params: { ...f.pages['page.learners'].params, id: { type: 'string' } },
      layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'one', block: 'form@2', props: { entity: 'engagement', mode: 'edit', command: 'engagement.change_referent', args: { id: 'params.id' }, title: { t: 'title.new' }, layout: [{ applies_when: { platform: 'web' }, fields: ['detail'] }] } }] },
    };
  });
  assert.ok(codes(b).includes('ui.form.target_hides_needed detail manager mobile'), `FORM VARIANT COMMAND FORM: ${JSON.stringify(b.errors)}`);
});
