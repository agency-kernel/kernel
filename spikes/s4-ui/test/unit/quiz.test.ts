// quiz@1 (k-media-catalogue-fields): a list's rows asked one at a time, scored on the reader's device. Its example is a
// valid node, its props are closed and bounded, the validator reads every field and share it names, a reader who may
// not read the page's record gets no block, and the score is right at its edges.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement as h } from 'react';
import { parse } from 'yaml';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, Node } from '@s4/schema';
import { outcomeOf, questionsOf, rightCount, sharesOf } from '../../web/src/blocks/quiz/logic.ts';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx, textOf } from './native-render.ts';

const { Play, QuizView } = await import('../../web/src/blocks/quiz/native.tsx');
const TENANT = 'oakridge-tutoring';
const cases = parse(readFileSync(join(import.meta.dirname, '..', '..', 'web/src/blocks/quiz/examples.yaml'), 'utf8')).cases;
const node = () => structuredClone(cases[0].node);
/** The report page with the example under its detail, narrowed to the page's record. */
const withQuiz = (change: (n: any, files: any) => void = () => {}) =>
  bundleFor(TENANT, (f: any) => {
    const p = f.pages['page.report'];
    p.data = { ...(p.data ?? {}), section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
    p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
    const n = node();
    change(n, f);
    p.layout.children[0].tabs[0].children.push(n);
  });

test('quiz: the example is a valid node, its props closed and bounded', () => {
  assert.ok(Node.safeParse(node()).success);
  const ok = (over: object) => BLOCK_PROPS['quiz@1'].safeParse({ ...node().props, ...over }).success;
  assert.ok(ok({}));
  const fields = node().props.fields;
  assert.equal(ok({ fields: { ...fields, answers: ['attitude'] } }), false, 'QUIZ: TWO ANSWERS AT LEAST');
  assert.equal(ok({ fields: { ...fields, answers: Array(11).fill('attitude') } }), false, 'QUIZ: TEN ANSWERS AT MOST');
  assert.equal(ok({ fields: { ...fields, hint: 'attitude' } }), false, 'QUIZ: NO OTHER FIELD');
  assert.equal(ok({ pass_percent: 50.5 }), false, 'QUIZ: A WHOLE SHARE');
  assert.equal(ok({ pass_percent: 0 }), false, 'QUIZ: A SHARE FROM 1');
  assert.equal(ok({ trophy_percent: 101 }), false, 'QUIZ: A SHARE TO 100');
  assert.equal(ok({ pass_from: 'principal.id' }), false, 'QUIZ: A SHARE FROM THE PAGE');
  // it sends nothing: there is no prop to name a command or an action
  for (const k of ['command', 'action', 'on_done']) assert.equal(ok({ [k]: 'report_section.hand_in' }), false, `QUIZ: NO ${k}`);
});

test('quiz: every field and share it names is one its page can read', () => {
  assert.deepEqual(withQuiz().errors, []);
  for (const [what, change] of [
    ['QUESTION', (n: any) => (n.props.fields.question = 'nope')],
    ['ANSWER', (n: any) => n.props.fields.answers.push('nope')],
    ['RIGHT', (n: any) => (n.props.fields.right = 'nope')],
    ['EXPLANATION', (n: any) => (n.props.fields.explanation = 'nope')],
  ] as const)
    assert.ok(withQuiz(change).errors.some((e) => e.code === 'ui.ref.unknown_field' && e.params.field === 'nope'), `QUIZ: UNKNOWN ${what} FIELD`);
  for (const k of ['pass_from', 'trophy_from']) assert.ok(withQuiz((n) => (n.props[k] = 'section.nope')).errors.length > 0, `QUIZ: UNKNOWN ${k}`);
});

test('quiz: not sent without its list, or without the record that narrows it', () => {
  const sent = (drop?: string, client = 'web-1') => {
    const { bundle } = withQuiz((n, f) => {
      delete n.props.trophy_from; // a share read from the record takes the block with it too: here only the list is narrowed
      if (drop) f.cedar.roles.coordinator.queries = f.cedar.roles.coordinator.queries.filter((q: string) => q !== drop);
    });
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: 'large', client: core.clients.find((c) => c.id === client)!, locale: 'en', route: 'page.report' }).doc;
    let hit = false;
    walkDoc(doc.root, (n: any) => void (hit ||= n.id === 'quiz' && n.block === 'quiz@1'));
    return hit;
  };
  for (const c of ['web-1', 'native-1.4']) assert.equal(sent(undefined, c), true, `QUIZ: SENT TO ${c}`);
  assert.equal(sent('q.report_scores.list'), false, 'QUIZ: NOT WITHOUT ITS LIST');
  assert.equal(sent('q.report_section.one'), false, 'QUIZ: NOT WITHOUT THE RECORD');
});

test('quiz: its own shares are sent for, even from an entry nothing else reads', () => {
  for (const k of ['pass_from', 'trophy_from']) {
    const { bundle, errors } = withQuiz((n, f) => {
      n.props.filter_from = { section_id: '"rs1"' };
      delete n.props.trophy_from;
      n.props[k] = 'section.rating_overall';
    });
    assert.deepEqual(errors, []);
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: 'large', client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: 'page.report' }).doc;
    assert.ok(doc.data.section, `QUIZ: THE ENTRY OF ${k} IS READ`);
  }
});

const F = { question: 'q', answers: ['a1', 'a2', 'a3'], right: 'r', explanation: 'why' };

test('quiz: an empty answer keeps its number; a question nobody could answer right is left out', () => {
  const rows = [
    { id: '1', q: 'Half of 6?', a1: '2', a2: null, a3: '3', r: 3, why: '3 + 3' },
    { id: '2', q: 'No right one', a1: '2', a2: '3', a3: null, r: 3 },
    { id: '3', q: 'One answer', a1: '2', a2: null, a3: null, r: 1 },
    { id: '4', q: null, a1: '2', a2: '3', r: 1 },
    { id: '5', q: 'No number', a1: '2', a2: '3', r: true },
    { id: '6', q: 'No number at all', a1: '2', a2: '3' },
  ];
  assert.deepEqual(questionsOf(rows as any, F), [{ id: '1', text: 'Half of 6?', answers: [{ n: 1, text: '2' }, { n: 3, text: '3' }], right: 3, explanation: '3 + 3' }], 'QUIZ: ANSWERS KEEP THEIR NUMBER');
});

test('quiz: its own shares, else the page’s, else the defaults; the trophy never below passing', () => {
  const p = { pass_from: 'quiz.pass', trophy_from: 'quiz.trophy', pass_percent: 40, trophy_percent: 90 };
  assert.deepEqual(sharesOf(p, { quiz: { pass: 60, trophy: 70 } }), { pass: 60, trophy: 70 }, 'QUIZ: ITS OWN SHARES');
  assert.deepEqual(sharesOf(p, { quiz: { pass: null, trophy: null } }), { pass: 40, trophy: 90 }, 'QUIZ: THE PAGE SHARES');
  for (const odd of [0, 101, 'half']) assert.deepEqual(sharesOf(p, { quiz: { pass: odd, trophy: odd } }), { pass: 40, trophy: 90 }, `QUIZ: ${odd} IS NO SHARE`);
  assert.deepEqual(sharesOf(p, {}), { pass: 40, trophy: 90 }, 'QUIZ: THE PAGE SHARES while the record is read');
  assert.deepEqual(sharesOf({}, {}), { pass: 50, trophy: 80 }, 'QUIZ: THE DEFAULT SHARES');
  assert.deepEqual(sharesOf(p, { quiz: { pass: 95, trophy: null } }), { pass: 95, trophy: 95 }, 'QUIZ: TROPHY NEVER BELOW PASSING');
});

test('quiz: a share is reached exactly at its edge, and the percent never says more than was reached', () => {
  const shares = { pass: 50, trophy: 80 };
  const at = (right: number, total: number) => outcomeOf(right, total, shares);
  assert.deepEqual(at(4, 5), { outcome: 'trophy', percent: 80 }, 'QUIZ: TROPHY AT ITS SHARE');
  assert.deepEqual(at(1, 2), { outcome: 'passed', percent: 50 }, 'QUIZ: PASSED AT ITS SHARE');
  assert.deepEqual(at(2, 5), { outcome: 'retry', percent: 40 });
  assert.deepEqual(at(0, 3), { outcome: 'retry', percent: 0 });
  // 79.6 %
  assert.deepEqual(at(39, 49), { outcome: 'passed', percent: 79 }, 'QUIZ: ROUNDED DOWN');
  const qs = questionsOf([{ id: '1', q: 'A', a1: 'x', a2: 'y', r: 1 }, { id: '2', q: 'B', a1: 'x', a2: 'y', r: 2 }] as any, F);
  assert.equal(rightCount(qs, [1, 1]), 1);
  assert.equal(rightCount(qs, [1, 2]), 2);
});

test('quiz, native: a question, its marks once answered, the result; error, loading and empty states', () => {
  const rows = [{ id: '1', comment: 'Half of 6?', attitude: '2', section_id: '3', score: 2 }];
  const p = { ...node().props, fields: { ...node().props.fields, explanation: 'why' } };
  const questions = questionsOf(rows as any, { question: 'comment', answers: ['attitude', 'section_id'], right: 'score' });
  const play = (start?: any) => textOf(html(h(Play, { p, ctx: recordsCtx(), questions: questions.map((q) => ({ ...q, explanation: '3 + 3' })), shares: { pass: 50, trophy: 80 }, start } as any)));
  const asked = play();
  for (const t of ['Question 1 of 1', 'Half of 6?', '2', '3']) assert.ok(asked.includes(t), `QUIZ NATIVE: ${t} in ${asked}`);
  for (const t of ['Right answer', '3 + 3', 'See the result']) assert.ok(!asked.includes(t), `QUIZ NATIVE: NOTHING TOLD BEFORE, ${t}`);
  const wrong = play({ given: [1], at: 0 });
  for (const t of ['Your answer', 'Right answer', 'Not quite', '3 + 3', 'See the result']) assert.ok(wrong.includes(t), `QUIZ NATIVE: ONCE ANSWERED ${t} in ${wrong}`);
  assert.ok(play({ given: [2], at: 1 }).includes('Bravo, the trophy is yours 1 right out of 1 (100%)'));
  assert.ok(play({ given: [1], at: 1 }).includes('Not yet: try again 0 right out of 1 (0%)'));
  const section = { rows: [{ id: 'rs1' }], can: {} };
  const draw = (data: object, ctx: object = {}) => textOf(html(h(QuizView, { node: node(), ctx: recordsCtx({ scope: { section: { id: 'rs1' } }, data: { section }, ...ctx }), meta: null, data: { res: { rows: [], can: {} }, loading: false, error: null, ...data } } as any)));
  assert.ok(draw({ res: { rows, can: {} } }).includes('Half of 6?'));
  const failed = draw({ error: { code: 'network.unreachable', params: {} } });
  assert.ok(failed.includes('This cannot be shown right now.') && !failed.includes('Nothing here yet') && !failed.includes('right out of'), `QUIZ NATIVE: A FAILED READ IS SAID in ${failed}`);
  assert.ok(draw({}).includes('Nothing here yet'), 'QUIZ NATIVE: EMPTY IS SAID');
  assert.notEqual(draw({ loading: true }), draw({}), 'loading is not empty');
  // the page's record: still read, or refused
  const none = { scope: { section: {} }, data: {} };
  assert.equal(draw({}, { ...none, pageLoading: true }), draw({ loading: true }), 'QUIZ NATIVE: ITS RECORD BEING READ IS SAID');
  const refused = draw({}, { ...none, data: { section: { rows: [], can: {}, error: { code: 'network.unreachable', params: {} } } } });
  assert.ok(refused.includes('This cannot be shown right now.'), `QUIZ NATIVE: ITS RECORD REFUSED IS SAID in ${refused}`);
  assert.ok(draw({ res: { rows, total: 3, can: {} } }).includes('2 more questions are not asked'), 'QUIZ NATIVE: SAYS WHAT IS LEFT OUT');
});
