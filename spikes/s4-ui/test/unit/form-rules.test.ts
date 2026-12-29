// Form rules on screen (ADR 033): the shared cases both evaluators run, then what a form shows, asks and sends.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { bundleFor, core } from './helpers.ts';
import { drawnValues, formStates, localDay, relationLookups, ruleHolds, sentBody, shownFields, type EntityMeta, type FieldForm, followHint } from '@s4/runtime';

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

// Followed fields (ADR 046): a pupil's town is their guardian's while they live together.
const FOLLOW: EntityMeta = {
  ...META,
  fields: [
    field('kind', 'text'),
    field('owner_id', 'uuid'),
    field('together', 'bool'),
    field('n', 'int'),
    { ...field('town', 'text'), follows: { from: 'owner', field: 'city', while: 'record.together == true', when: { kind: 'pupil' }, source: { kind: 'guardian' } } },
    { ...field('nick', 'text'), follows: { from: 'owner', field: 'city', while: null, when: {}, source: {} } },
  ],
};
const pupil = { kind: 'pupil', owner_id: 'g', together: true, town: 'Alder' };
const guardian = { kind: 'guardian', city: 'Birch' };
const follow = (values: Record<string, unknown>, owner: Record<string, unknown> | null | undefined, stored?: Record<string, unknown>) =>
  formStates(FOLLOW, values, { ...at, ...(owner === undefined ? {} : { related: { owner } }), ...(stored ? { stored } : { create: true }) });

test('a followed field shows the source while it follows, and is the person\'s own again after', () => {
  const on = follow({ ...pupil, town: 'typed' }, guardian, { ...pupil, together: false });
  assert.deepEqual([on.town.read_only, on.town.stored, on.town.sent, on.town.follows], [true, 'Birch', false, 'linked'], 'FOLLOW UI: the field does not show its source');
  assert.equal(drawnValues({ town: 'typed' }, on).town, 'Birch');
  for (const [why, values, owner] of [
    ['off', { ...pupil, together: false }, guardian],
    ['no link', { ...pupil, owner_id: null }, null],
    ['who follows', { ...pupil, kind: 'tutor' }, guardian],
    ['who is followed', pupil, { ...guardian, kind: 'tutor' }],
  ] as const)
    assert.deepEqual([follow(values, owner, pupil).town.read_only, follow(values, owner, pupil).town.follows], [false, undefined], `FOLLOW UI OPEN: locked, ${why}`);
  assert.equal(on.nick, undefined, 'a start value is the server\'s, and locks nothing');
  assert.equal(follow(pupil, guardian).town.stored, 'Birch', 'on a create too');
});

test('a source its reader cannot see leaves the stored copy, and nothing to turn on', () => {
  const s = follow(pupil, null, pupil);
  assert.deepEqual([s.town.read_only, s.town.stored], [true, 'Alder'], 'FOLLOW UI HIDDEN: the copy was opened or emptied');
  assert.equal(s.together?.read_only ?? false, false, 'whoever may edit the pupil may stop it');
  const apart = { ...pupil, together: false };
  const t = follow(apart, null, apart);
  assert.deepEqual([t.together?.read_only, t.together?.stored, t.town.read_only], [true, false, false], 'FOLLOW UI START: offered to who cannot make it start');
  // While the source is read, the stored copy shows; a masked field of it never empties the copy.
  assert.equal(follow(pupil, undefined, pupil).town.stored, 'Alder');
  assert.equal(follow(pupil, { kind: 'guardian', city: null }, pupil).town.stored, 'Alder', 'FOLLOW UI MASK: a masked value emptied the copy');
});

test('a followed condition that fails is false', () => {
  const meta = { ...FOLLOW, fields: FOLLOW.fields.map((f) => (f.name === 'town' ? { ...f, follows: { ...f.follows!, while: 'record.n > 3' } } : f)) };
  const s = (n: unknown) => formStates(meta, { ...pupil, n }, { ...at, related: { owner: guardian }, stored: pupil }).town.read_only;
  assert.deepEqual([s(null), s(3), s(4)], [false, false, true], 'FOLLOW UI ERROR: a failed condition took the value away');
});

test('while the link changes the form never shows one record\'s value as another\'s', () => {
  const next = { ...pupil, owner_id: 'h' };
  for (const [why, owner] of [['not read yet', undefined], ['hidden', null]] as const) {
    const s = follow(next, owner, pupil).town;
    assert.deepEqual([s.read_only, s.follows, s.sent], [false, undefined, true], `FOLLOW UI LINK: the copy of the link before, said to be this one's (${why})`);
    assert.equal(follow(pupil, owner, { ...pupil, together: false }).town.follows, undefined, `FOLLOW UI LINK STARTS: what was the pupil's own, said to be the guardian's (${why})`);
    assert.equal(follow(pupil, owner).town.follows, undefined, `FOLLOW UI LINK NEW: a new record has no copy yet (${why})`);
  }
  assert.equal(follow(next, guardian, pupil).town.stored, 'Birch');
  assert.equal(follow(next, { ...guardian, city: null }, pupil).town.stored, null, 'FOLLOW UI LINK EMPTY: the other guardian has no town');
});

test('a yes or no is locked only where its other answer starts to follow a hidden source', () => {
  const locked = (values: Record<string, unknown>, owner: Record<string, unknown> | null | undefined, stored?: Record<string, unknown>, meta = FOLLOW) =>
    formStates(meta, values, { ...at, ...(owner === undefined ? {} : { related: { owner } }), ...(stored ? { stored } : { create: true }) }).together?.read_only ?? false;
  const apart = { ...pupil, together: false };
  assert.equal(locked(apart, null, apart), true, 'FOLLOW UI START');
  assert.equal(locked(pupil, null, apart), true, 'ticked while the source was seen, then another link');
  const unsaid = { ...pupil, together: null };
  const no = { ...FOLLOW, fields: FOLLOW.fields.map((f) => (f.name === 'town' ? { ...f, follows: { ...f.follows!, while: 'record.together == false' } } : f)) };
  assert.deepEqual([locked(unsaid, null, unsaid), locked(unsaid, null, unsaid, no)], [true, true], 'FOLLOW UI UNSAID: one of the two answers starts it');
  for (const [why, got] of [
    ['the source is seen', locked(apart, guardian, apart)],
    ['the source is not read yet', locked(apart, undefined, apart)],
    ['the link was cleared', locked({ ...pupil, owner_id: null }, null, apart)],
    ['who never follows', locked({ ...apart, kind: 'tutor' }, null, { ...apart, kind: 'tutor' })],
    ['it follows, and may stop', locked(pupil, null, pupil)],
    ['a new record', locked(apart, null)],
  ] as const)
    assert.equal(got, false, `FOLLOW UI TOGGLE: locked, ${why}`);
  const on = (follows: object, extra: any[] = []): EntityMeta => ({ ...FOLLOW, fields: [...FOLLOW.fields.map((f) => (f.name === 'town' ? { ...f, follows: { ...f.follows!, ...follows } } : f)), ...extra] });
  const two = on({ while: 'record.together == true && record.n > 3' }, [field('other', 'bool')]);
  assert.deepEqual([locked({ ...apart, n: 1 }, null, apart, two), locked({ ...apart, n: 4 }, null, apart, two)], [false, true], 'FOLLOW UI TOGGLE: it starts nothing yet');
  const other = formStates(two, { ...apart, n: 4 }, { ...at, related: { owner: null }, stored: apart }).other;
  assert.equal(other.read_only, false, 'FOLLOW UI TOGGLE OTHER: a yes or no the condition does not read');
  assert.equal(locked(apart, null, apart, on({ from: null, field: 'nick' })), false, 'FOLLOW UI TOGGLE OWN: its own record is no hidden source');
  const during = formStates(two, { ...pupil, n: 4 }, { ...at, related: { owner: null }, stored: { ...pupil, n: 4 } });
  assert.equal(during.other.read_only, false, 'FOLLOW UI TOGGLE OTHER: locked while the record follows');
  const ruled = { ...FOLLOW, fields: FOLLOW.fields.map((f) => (f.name === 'together' ? { ...f, form: { required: 'true', when_hidden: 'clear' as const } } : f)) };
  assert.equal(locked(apart, null, undefined, ruled), false, 'FOLLOW UI TOGGLE NEW: a new record, the field with a rule of its own');
  // not a yes/no: most of its values start nothing, and the server refuses the one that does
  const chosen = on({ while: "record.nick == 'with'" });
  assert.equal(formStates(chosen, apart, { ...at, related: { owner: null }, stored: apart }).nick, undefined);
});

test('a field that follows another field of its own record says so', () => {
  const meta: EntityMeta = { ...FOLLOW, fields: [...FOLLOW.fields.filter((f) => f.name !== 'town'), { ...field('town', 'text'), follows: { from: null, field: 'nick', while: 'record.together == true', when: {}, source: {} } }] };
  const s = formStates(meta, { ...pupil, owner_id: null, nick: 'Cedar' }, { ...at, stored: pupil });
  assert.deepEqual([s.town.read_only, s.town.stored, s.town.sent], [true, 'Cedar', false], 'FOLLOW UI OWN: it does not show the other field');
  assert.equal(followHint(s.town)?.key, 'form.follows_own', 'FOLLOW UI OWN HINT: there is no linked record');
  assert.equal(followHint(follow(pupil, guardian, pupil).town)?.key, 'form.follows');
  const closed = formStates({ ...META, fields: [{ ...field('title', 'text'), form: { read_only: 'true', when_hidden: 'clear' } }] }, {}, { ...at, stored: {} }).title;
  assert.deepEqual([closed.read_only, followHint(closed), followHint(undefined)], [true, null, null], 'FOLLOW UI HINT: said under a field that follows nothing');
});

test('the other rules read what a followed field will hold, and a time of the source is drawn as one', () => {
  const meta: EntityMeta = {
    ...FOLLOW,
    fields: [...FOLLOW.fields, { ...field('notes', 'text'), form: { visible: "record.town == 'Birch'", when_hidden: 'clear' } }, { ...field('since', 'timestamp'), follows: { from: 'owner', field: 'since', while: 'record.together == true', when: {}, source: {} } }],
  };
  const since = new Date('2027-01-05T09:00:00Z');
  const s = formStates(meta, pupil, { ...at, related: { owner: { ...guardian, since } }, stored: pupil });
  assert.equal(s.notes.visible, true, 'FOLLOW UI CHAIN: a rule read the copy the write replaces');
  assert.equal(s.since.stored, '2027-01-05T09:00:00.000Z', 'FOLLOW UI TIME');
  const hidden: EntityMeta = { ...meta, fields: meta.fields.map((f) => (f.name === 'town' ? { ...f, form: { visible: 'false', when_hidden: 'clear' } } : f)) };
  assert.equal(formStates(hidden, pupil, { ...at, related: { owner: guardian }, stored: pupil }).town.follows, undefined);
});

test('a decimal that follows is drawn as the server sends one', () => {
  const fee = (from: string | null) => ({ ...field('fee', 'decimal'), rules: { scale: 2 }, follows: { from, field: 'rate', while: 'record.together == true', when: {}, source: {} } });
  const s = (from: string | null, owner: Record<string, unknown> | null, own = '9.00') =>
    formStates({ ...FOLLOW, fields: [...FOLLOW.fields, fee(from), { ...field('rate', 'decimal'), rules: { scale: 2 } }] }, { ...pupil, rate: own }, { ...at, related: { owner }, stored: { ...pupil, fee: '1234.50' } }).fee.stored;
  assert.equal(s('owner', { ...guardian, rate: 12.5 }), '12.50', 'FOLLOW UI DECIMAL: a bare number');
  assert.equal(s('owner', null), '1234.50', 'FOLLOW UI DECIMAL: the stored copy, a bare number');
  assert.equal(s(null, null, '7.10'), '7.10', 'FOLLOW UI DECIMAL: its own record, a bare number');
  assert.equal(s('owner', { ...guardian, rate: null }, undefined), '1234.50');
  const count: EntityMeta = { ...FOLLOW, fields: [...FOLLOW.fields, { ...fee('owner'), type: 'int', rules: {} }] };
  assert.equal(formStates(count, pupil, { ...at, related: { owner: { ...guardian, rate: 3 } }, stored: pupil }).fee.stored, 3, 'a whole number stays one');
});

test('an input of a command is not the followed field of the same name', () => {
  const input = { name: 'town', type: 'text', label: 'Town', required: false, options: [] };
  const meta = { ...FOLLOW, commands: { move: { inputs: [input] } } } as any as EntityMeta;
  const s = formStates(meta, { ...pupil, town: 'Cedar' }, { ...at, related: { owner: guardian }, stored: pupil }, 'thing.move');
  assert.deepEqual(sentBody({ inputs: { town: 'Cedar' } }, s), { inputs: { town: 'Cedar' } }, 'FOLLOW UI INPUT: what was asked for was never sent');
});
