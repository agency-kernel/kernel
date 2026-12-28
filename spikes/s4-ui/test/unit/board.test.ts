// board@1 (k-assign-board-ui): the pure part. A proposal read, a card moved, never out of or into a frozen column, and
// what is saved: every open column with its cards, on the version shown.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from './helpers.ts';
import { differs, LEFT, move, namesOf, placementOf, saveBody, targetsOf } from '../../web/src/blocks/board/logic.ts';

// Stored: Tom's part has Eve (planned for it) and Ana; Una's has Cy and Ben; Ivo's report is signed (frozen) with Di.
// Proposed: Ben goes to Tom (fewest pupils); Fay is placed nowhere.
const ANSWER = {
  version: 7,
  parts: [
    { occurrence_id: 'o1', provider_id: 't1', frozen: false, now: ['p5', 'p1'], pupils: [{ party_id: 'p5', because: 'planned_for' }, { party_id: 'p1', because: 'usual_pair' }, { party_id: 'p2', because: 'even_load' }] },
    { occurrence_id: 'o2', provider_id: 't2', frozen: false, now: ['p3', 'p2'], pupils: [{ party_id: 'p3', because: 'frequent_pair' }] },
    { occurrence_id: 'o3', provider_id: 't3', frozen: true, now: ['p4'], pupils: [{ party_id: 'p4', because: 'closed_part' }] },
  ],
  left: ['p6'],
  truncated: false,
};
const ids = (b: { columns: { cards: { id: string }[] }[]; left: { id: string }[] }) => [...b.columns.map((c) => c.cards.map((x) => x.id)), b.left.map((x) => x.id)];

test('an answer read as two boards: what is stored (each part as it is now) and what is proposed, each card once', () => {
  const p = placementOf(ANSWER)!;
  assert.deepEqual(ids(p.stored), [['p5', 'p1'], ['p3', 'p2'], ['p4'], ['p6']], 'BOARD: IT OPENS ON WHAT IS STORED');
  assert.deepEqual(ids(p.offer), [['p5', 'p1', 'p2'], ['p3'], ['p4'], ['p6']]);
  assert.equal(p.stored.version, 7);
  // a stored card where the proposal has it keeps the reason; one elsewhere has none
  assert.deepEqual(p.stored.columns[0].cards.map((c) => c.why), ['planned_for', 'usual_pair']);
  assert.equal(p.stored.columns[1].cards[1].why, null);
  for (const bad of [null, 'x', {}, { version: 'one', parts: [] }, { version: 1 }]) assert.equal(placementOf(bad), null, JSON.stringify(bad));
  const twice = placementOf({ version: 1, parts: [{ occurrence_id: 'o1', now: ['p1'], pupils: [{ party_id: 'p1' }] }, { occurrence_id: 'o2', now: ['p1'], pupils: [{ party_id: 'p1' }] }], left: ['p1'] })!;
  assert.deepEqual(ids(twice.stored), [['p1'], [], []], 'BOARD: A CARD IS IN ONE COLUMN');
});

test('a card moves to an open column or to none, and loses its reason; never out of or into a frozen column', () => {
  const b = placementOf(ANSWER)!.stored;
  assert.deepEqual(targetsOf(b, 'p1'), ['o1', 'o2', LEFT], 'BOARD: A FROZEN COLUMN TAKES NO CARD');
  assert.deepEqual(targetsOf(b, 'p4'), [], 'BOARD: A FROZEN COLUMN KEEPS ITS CARDS');
  const m = move(b, 'p1', 'o2');
  assert.deepEqual(m.columns[1].cards.at(-1), { id: 'p1', why: null });
  assert.equal(move(b, 'p1', 'o3'), b, 'BOARD: A FROZEN COLUMN TAKES NO CARD');
  assert.equal(move(b, 'p4', 'o1'), b);
  assert.equal(move(b, 'nobody', 'o1'), b);
  assert.deepEqual(ids(move(b, 'p6', 'o2'))[1], ['p3', 'p2', 'p6']);
});

test('the card a part was planned for stays in it: the server would put it back', () => {
  const p = placementOf(ANSWER)!;
  assert.deepEqual(targetsOf(p.stored, 'p5'), [], 'BOARD: THE PLANNED PUPIL STAYS');
  assert.deepEqual(targetsOf(p.offer, 'p5'), []);
  assert.equal(move(p.stored, 'p5', LEFT), p.stored);
});

test('what is saved: the version shown and every open column with its cards, an empty one too; a frozen one never', () => {
  const b = move(placementOf(ANSWER)!.stored, 'p1', 'o2');
  assert.deepEqual(saveBody(b), { version: 7, parts: [{ occurrence_id: 'o1', pupils: ['p5'] }, { occurrence_id: 'o2', pupils: ['p3', 'p2', 'p1'] }] }, 'BOARD: THE SAVE NAMES EVERY OPEN COLUMN');
});

test('a board differs from another when a card is elsewhere, not when the order in a column changed', () => {
  const p = placementOf(ANSWER)!;
  assert.equal(differs(p.stored, p.stored), false);
  assert.equal(differs(p.offer, p.stored), true, 'BOARD: THE PROPOSAL CAN BE SAVED AS IT IS');
  assert.equal(differs(move(move(p.stored, 'p1', 'o2'), 'p1', 'o1'), p.stored), false, 'moved back: nothing to save');
});

test('names by id: one field, or several joined; a row with none of them is left out', () => {
  const rows = [{ id: 'a', first_name: 'Ana', last_name: 'Martin' }, { id: 'b', first_name: '', last_name: '' }, { id: 'c', name: 'Cy' }] as any;
  assert.deepEqual([...namesOf(rows, ['first_name', 'last_name'])], [['a', 'Ana Martin']]);
  assert.deepEqual([...namesOf(rows, 'name')], [['c', 'Cy']]);
});

/** The board on a page of its own, compiled for `roles`; `save`: its save call, declared as the routes manifest will,
 *  and given to coordinators (`granted`) or to nobody (`denied`). */
function compiled(roles: string[], save: 'granted' | 'denied') {
  const node: any = parse(readFileSync(new URL('../../web/src/blocks/board/examples.yaml', import.meta.url), 'utf8')).cases[0].node;
  const files: any = structuredClone(loadTenant('oakridge-tutoring'));
  const c: any = structuredClone(core);
  {
    node.props.save = { call: 'occurrences.assignment_save' };
    c.calls['occurrences.assignment_save'] = { method: 'PUT', path: '/v1/occurrences/{id}/assignment', input: [], at: {}, preview: true, action: 'edit', entity: 'occurrence', declared: true };
    files.tenant.calls = [...files.tenant.calls, 'occurrences.assignment_save'];
    if (save === 'granted') files.cedar.roles.coordinator.calls = [...files.cedar.roles.coordinator.calls, 'occurrences.assignment_save'];
  }
  files.pages['page.split'] = { format: 'ui/1', id: 'page.split', route: '/split', title: 'Split', layout: { type: 'stack', id: 'root', children: [node] } };
  const { bundle, errors } = buildBundle(c, files);
  assert.deepEqual(errors, []);
  const client = c.clients.find((x: any) => x.id === 'web-1');
  const doc: any = compileScreen(bundle, { roles, size: 'expanded' as any, client, locale: 'en', route: 'page.split' }).doc;
  return doc.root.children.find((n: any) => n.id === 'board') ?? null;
}

test('a reader who may not ask for the proposal, or read the names, gets no board; one who may not save gets it read only', () => {
  assert.equal(compiled(['manager'], 'granted'), null, 'BOARD: A READER WHO MAY NOT ASK GETS NO BOARD');
  // tutors may ask, but may not read the learners the cards are named by
  assert.equal(compiled(['tutor'], 'granted'), null, 'BOARD: A READER WHO MAY NOT READ THE NAMES GETS NO BOARD');
  const coordinator = compiled(['coordinator'], 'granted');
  assert.equal(coordinator?.props.read.call, 'occurrences.assignment');
  assert.equal(coordinator?.props.save?.call, 'occurrences.assignment_save');
  const reader = compiled(['coordinator'], 'denied');
  assert.ok(reader, 'the board is there');
  assert.equal(reader.props.save, undefined, 'BOARD: A READER WHO MAY NOT SAVE GETS NO SAVE');
});

test('moves not saved, or a save on its way, hold popups back on web and native (ADR 036)', () => {
  for (const f of ['web', 'native']) {
    const src = readFileSync(new URL(`../../web/src/blocks/board/${f}.tsx`, import.meta.url), 'utf8');
    assert.match(src, /useHoldPopups\(view\.state === 'ready' && \(view\.changed \|\| view\.saving\)\)/, `BOARD: MOVES NOT SAVED HOLD POPUPS (${f})`);
  }
});
