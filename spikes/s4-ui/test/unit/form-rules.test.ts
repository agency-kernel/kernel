// Form rules on screen (ADR 033): the shared cases both evaluators run, then what a form shows, asks and sends.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { bundleFor, core } from './helpers.ts';
import { drawnValues, formStates, localDay, relationLookups, ruleHolds, sentBody, shownFields, type EntityMeta, type FieldForm } from '@s4/runtime';

const CASES = new URL('../../../../crates/manifest/tests/form-rules.cases.json', import.meta.url);

test('the shared cases hold in the renderer', () => {
  const file = JSON.parse(readFileSync(CASES, 'utf8'));
  assert.ok(file.cases.length > 30);
  const wrong = file.cases.filter((c: any) => ruleHolds(c.expr, { record: c.record, related: c.related ?? {}, settings: c.settings ?? {}, today: file.today }) !== c.holds).map((c: any) => c.name);
  assert.deepEqual(wrong, [], 'FORM CASES UI: the renderer decides a shared case differently');
});

const field = (name: string, type: string, form?: Partial<FieldForm>) => ({ name, type, nullable: true, required: false, label: name, rules: {}, options: [], form: form ? { when_hidden: 'clear' as const, ...form } : null });
const META: EntityMeta = {
  entity: 'thing',
  label: 'Thing',
  fields: [
    field('kind', 'text'),
    field('c', 'text', { visible: "record.b == 'x'", required: 'true' }),
    field('b', 'text', { visible: "record.kind == 'a'" }),
    field('n', 'int'),
    field('note', 'text', { required: 'record.n > 3', read_only: "record.kind == 'z'" }),
    field('old', 'text', { visible: "record.kind == 'a'", when_hidden: 'refuse' }),
    field('due_at', 'timestamp'),
    field('late', 'text', { visible: 'record.due_at < now' }),
    field('owner_id', 'uuid'),
    field('desk', 'text', { visible: "related.owner != null && related.owner.kind == 'staff'" }),
    field('badge', 'text', { required: "related.owner.kind == 'staff'", read_only: "related.owner.kind == 'x'" }),
  ],
  states: [],
  commands: {},
  form: { relations: [{ name: 'owner', entity: 'person', on: 'owner_id', to: 'id', where: {}, also: {} }], defaults: { kind: 'a' }, time_zone: 'Europe/Paris' },
};
const at = { now: new Date('2026-01-05T10:00:00Z'), today: '2026-01-05' };

test('a field hidden by a cleared one is hidden too, and neither is asked nor sent', () => {
  const on = formStates(META, { kind: 'a', b: 'x', c: '1' }, at);
  assert.deepEqual([on.b.visible, on.c.visible, on.c.required], [true, true, true]);
  const off = formStates(META, { kind: 'k', b: 'x', c: '1' }, at);
  assert.deepEqual([off.b.visible, off.c.visible, off.c.required], [false, false, false], 'FORM UI CHAIN: a field followed a value the write clears');
  assert.deepEqual([shownFields(['kind', 'b', 'c'], off), sentBody({ kind: 'k', b: 'x', inputs: {} }, off)], [['kind'], { kind: 'k', inputs: {} }], 'FORM UI SENT: a hidden field was sent');
});

test("a condition reads the agency's own setting", () => {
  const meta: EntityMeta = { ...META, fields: [field('kind', 'text'), field('town', 'text', { visible: 'record.kind in settings.kinds', required: 'settings.strict' })] };
  const of = (settings: Record<string, unknown>) => formStates({ ...meta, form: { ...META.form!, settings } }, { kind: 'a' }, at).town;
  assert.deepEqual([of({ kinds: ['a'], strict: true }).visible, of({ kinds: ['b'], strict: true }).visible], [true, false], 'FORM UI SETTING: the agency\'s list did not decide');
  assert.equal(of({ kinds: ['a'], strict: false }).required, false);
});

test('required and read-only follow the values as typed, and an error never opens', () => {
  const s = (v: Record<string, unknown>) => formStates(META, v, at).note;
  assert.equal(s({ n: '4' }).required, true);
  assert.equal(s({ n: 3 }).required, false);
  assert.equal(s({ n: '' }).required, true, 'an order comparison with nothing fails, so the field is required');
  assert.deepEqual([s({ n: 1, kind: 'z' }).read_only, s({ n: 1 }).read_only], [true, false]);
});

test('a value typed before its field locks is not sent, drawn or read by a condition', () => {
  const meta: EntityMeta = { ...META, fields: [field('same', 'text'), field('street', 'text', { read_only: "record.same == 'y'" }), field('floor', 'text', { visible: "record.street == 'New'" }), field('once', 'text', { read_only: 'record.once != null' }), field('kept', 'text', { visible: "record.same != 'y'", when_hidden: 'keep' }), field('after', 'text', { visible: "record.kept == 'typed'" })] };
  const stored = { street: 'Old', once: null, kept: 'before' };
  const typed = { same: 'y', street: 'New', floor: '2', once: 'x', kept: 'typed' };
  const s = formStates(meta, typed, { ...at, stored });
  assert.equal(s.street.read_only, true);
  assert.deepEqual(sentBody({ same: 'y', street: 'New' }, s), { same: 'y' }, 'FORM UI LOCKED: a value typed before the lock was sent');
  assert.equal(drawnValues(typed, s).street, 'Old', 'FORM UI LOCKED DRAWN: the field shows a value nobody saves');
  assert.deepEqual([s.floor.visible, s.after.visible], [false, false], 'FORM UI LOCKED READ: a condition followed a value the write does not carry');
  assert.equal(s.once.read_only, false, 'FORM UI LOCKED ITSELF: typing locked the field, so nobody can take it back');
  const open = formStates(meta, { ...typed, same: 'n' }, { ...at, stored });
  assert.deepEqual([open.street.sent, drawnValues(typed, open).street, open.floor.visible], [true, 'New', true], 'unlocked, the text typed is back');
  const made = formStates({ ...meta, form: { ...META.form!, defaults: { street: 'Main' } } }, typed, { ...at, create: true });
  assert.deepEqual([made.street.sent, drawnValues(typed, made).street], [false, 'Main'], 'a create stores the default');
});

test('a field that must be emptied before it hides stays on screen while it holds a value', () => {
  assert.equal(formStates(META, { kind: 'k', old: 'v' }, at).old.visible, true, 'FORM UI REFUSE: nobody can empty a field they do not see');
  assert.equal(formStates(META, { kind: 'k', old: '' }, at).old.visible, false);
});

test('a timestamp is compared with now, a related record as its reader sees it', () => {
  assert.equal(formStates(META, { due_at: '2026-01-05T09:00:00Z' }, at).late.visible, true);
  assert.equal(formStates(META, { due_at: '2026-01-05T11:00:00Z' }, at).late.visible, false);
  const desk = (owner: Record<string, unknown> | null) => formStates(META, { owner_id: 'u' }, { ...at, related: { owner } }).desk.visible;
  assert.deepEqual([desk({ kind: 'staff' }), desk({ kind: 'x' }), desk(null)], [true, false, false]);
  assert.deepEqual(relationLookups(META, { owner_id: 'u' }), [{ name: 'owner', entity: 'person', equals: { id: 'u' } }]);
  assert.equal(relationLookups(META, { owner_id: '' })[0].equals, null, 'nothing chosen, nothing to read');
});

test('a create starts from the defaults the conditions read; a related record not known decides nothing', () => {
  assert.equal(formStates(META, {}, { ...at, create: true }).b.visible, true, 'FORM UI DEFAULT: the write stores the default, so the form must read it');
  assert.equal(formStates(META, {}, at).b.visible, false, 'an edit reads the stored value');
  const unread = formStates(META, { owner_id: 'u' }, at);
  assert.equal(unread.desk.visible, true, 'a field was hidden on a guess');
  assert.deepEqual([unread.badge.required, unread.badge.read_only], [false, false], 'FORM UI UNKNOWN: a field was asked for or locked on a guess');
  assert.deepEqual([localDay(new Date('2026-01-05T23:30:00Z'), 'Europe/Paris'), localDay(new Date('2026-01-05T23:30:00Z'), 'UTC')], ['2026-01-06', '2026-01-05']);
});

test('an emptied field that hides is still sent, so the write stores it empty', () => {
  const states = formStates(META, { kind: 'k', old: '', b: 'x' }, at);
  assert.deepEqual([states.old.visible, sentBody({ b: 'x', old: '' }, states)], [false, { old: '' }]);
});

test('a form may not put its own show_if on a field whose visibility the server decides', () => {
  const contract = core.records.membership;
  const codes = () =>
    bundleFor('lumen-learning', (f: any) => {
      f.pages['page.collaborator_new'] = {
        format: 'ui/1', id: 'page.collaborator_new', route: '/collaborators/new', title: { t: 'title.enrol' },
        layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'grant', block: 'form@2', props: {
          entity: 'membership', mode: 'create', title: { t: 'title.enrol' }, command: 'learner.create', layout: [{ fields: [{ field: 'role', show_if: "form.role != 'x'" }] }] } }] },
      };
    }).errors.filter((e: any) => e.params?.field === 'role').map((e: any) => e.code);
  assert.deepEqual(codes(), [], 'a display-only condition on a field without a rule');
  const before = contract.ruled;
  contract.ruled = ['role'];
  try {
    assert.deepEqual(codes(), ['ui.form.show_if_on_ruled_field'], 'FORM UI TWO CONDITIONS: a form may contradict the server');
  } finally {
    contract.ruled = before;
  }
});

test("a command's inputs follow their conditions over the inputs and the record", () => {
  const input = (name: string, form?: Partial<FieldForm>) => ({ name, type: 'text', label: name, required: false, options: [], form: form ? { when_hidden: 'clear' as const, ...form } : null });
  const meta = {
    ...META,
    commands: {
      stop: {
        label: 'Stop',
        inputs: [
          input('why'),
          input('detail', { visible: "inputs.why == 'other'", required: "record.kind == 'a'" }),
          input('next', { visible: 'inputs.detail != null' }),
          input('call', { visible: "inputs.why != 'closed'", when_hidden: 'refuse' }),
        ],
      },
    },
  } as unknown as EntityMeta;
  const of = (v: Record<string, unknown>, command?: string) => formStates(meta, v, { now: new Date(), today: '2026-01-01' }, command);
  const asked = of({ kind: 'a', why: 'other', detail: 'x', next: 'y' }, 'thing.stop');
  assert.deepEqual([asked.detail.visible, asked.detail.required, asked.next.visible], [true, true, true], 'FORM INPUT UI: a shown input is asked for');
  assert.equal(of({ kind: 'b', why: 'other' }, 'thing.stop').detail.required, false);
  const closed = { kind: 'a', why: 'closed', detail: 'x', next: 'y', call: 'z' };
  const states = of(closed, 'thing.stop');
  assert.deepEqual([states.detail.visible, states.next.visible, states.call.visible], [false, false, true], 'FORM INPUT UI CHAIN: a hidden input reads as not given');
  assert.deepEqual(sentBody({ inputs: { why: 'closed', detail: 'x', next: 'y', call: 'z' }, version: 1 }, states), { inputs: { why: 'closed', call: 'z' }, version: 1 }, 'FORM INPUT UI SENT: a hidden input was sent');
  // a field locked after it was typed in is not sent, so the server decides the input without it
  const locked = { ...meta, fields: [field('kind', 'text'), field('street', 'text', { read_only: "record.kind == 'z'" })], commands: { stop: { label: 'Stop', inputs: [input('floor', { visible: "record.street == 'New'" })] } } } as unknown as EntityMeta;
  const typed = (kind: string) => formStates(locked, { kind, street: 'New' }, { now: new Date(), today: '2026-01-01', stored: { street: 'Old' } }, 'thing.stop').floor.visible;
  assert.deepEqual([typed('a'), typed('z')], [true, false], 'FORM INPUT UI RECORD: an input followed a value the form does not send');
  assert.equal(of(closed, 'thing.update').detail, undefined, 'only the command that declares them');
});
