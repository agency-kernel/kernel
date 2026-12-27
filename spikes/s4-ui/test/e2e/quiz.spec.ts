// quiz@1 (k-media-catalogue-fields): one question at a time, what was right once one is chosen, the result at the end
// by the quiz's own share, and a fresh start. The list is asked narrowed to the page's record and nothing else leaves
// the page: no write of any kind.
import { test, expect, type Locator, type Page, type Route } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const NODE = parse(readFileSync(new URL('../../web/src/blocks/quiz/examples.yaml', import.meta.url), 'utf8')).cases[0].node;
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function open(page: Page, o: { rows?: object[]; status?: number; record?: number; recordAfter?: number; total?: number; trophy?: number; base?: string; client?: string; slow?: (id: string) => number } = {}) {
  const rows = o.rows ?? [
    { id: 'q1', comment: 'Half of 6?', attitude: '2', section_id: '3', score: 2 },
    { id: 'q2', comment: 'Half of 8?', attitude: '4', section_id: '5', score: 1 },
    { id: 'q3', comment: 'Half of 9?', attitude: '4.5', section_id: '4', score: 1 },
    { id: 'q4', comment: 'Half of 4?', attitude: '2', section_id: '1', score: 1 },
  ];
  const files: any = structuredClone(loadTenant(TENANT));
  const p = files.pages['page.report'];
  p.data = { section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
  p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
  p.layout.children[0].tabs[0].children.push(structuredClone(NODE));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === (o.client ?? 'web-1'))!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/${client.id}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: URLSearchParams[] = [];
  const sent: string[] = [];
  page.on('request', (r) => r.method() !== 'GET' && sent.push(`${r.method()} ${r.url()}`));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    // a command answers, and the page reads everything again, slowly
    if (route.request().method() === 'POST') return json(route, 200, { record: { id: 'rs1' } });
    if (kind === 'records' && entity === 'report_section' && id) {
      if (sent.length || o.recordAfter) await new Promise((r) => setTimeout(r, o.recordAfter ?? 500));
      if (o.record) return json(route, o.record, { code: 'internal.error', params: {} });
    }
    if (kind === 'records' && entity === 'report_section' && id) return json(route, 200, { _can: { hand_in: true }, id, role: 'tutor', status: 'draft', occurrence_id: 'occ-7', rating_overall: o.trophy ?? null });
    if (kind === 'records' && entity === 'report_score') {
      asked.push(u.searchParams);
      const of = u.searchParams.get('f.section_id')!;
      await new Promise((r) => setTimeout(r, o.slow?.(of) ?? 0));
      if (of === 'rs2') return json(route, 200, { items: [{ ...rows[0], id: 'other', comment: 'Of the other quiz' }], total: 1, can: {} });
      return o.status ? json(route, o.status, { code: 'internal.error', params: {} }) : json(route, 200, { items: rows, total: o.total ?? rows.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${o.base ?? WEB}/?tenant=${TENANT}&roles=coordinator&client=${client.id}&locale=en#/page.report?id=rs1`);
  if (!o.base && !o.record && !o.recordAfter) await expect(page.locator('[data-node="detail"][data-record="rs1"]')).toBeVisible();
  return { block: page.locator('[data-node="quiz"]'), asked, sent };
}

/** Answers every question in turn: the number of the answer to each. */
async function play(block: Locator, answers: number[]) {
  for (const n of answers) {
    await block.locator(`[data-answer="${n}"]`).click();
    await block.getByRole('button', { name: /Next question|See the result/ }).click();
  }
}

test('one question at a time; what was right is told once one is chosen, and choosing again changes nothing', async ({ page }) => {
  const { block, asked } = await open(page);
  const quiz = block.locator('[data-question]');
  await expect(quiz).toHaveCount(1);
  await expect(block.getByRole('heading', { name: 'Half of 6?' })).toBeVisible();
  await expect(block.getByText('Question 1 of 4')).toBeVisible();
  await expect(block.locator('[data-mark]'), 'QUIZ: NOTHING TOLD BEFORE').toHaveCount(0);
  await expect(block.getByRole('button', { name: 'Next question' }), 'QUIZ: NOT PAST A QUESTION UNANSWERED').toHaveCount(0);
  await block.locator('[data-answer="1"]').click();
  await expect(block.locator('[data-answer="1"]'), 'QUIZ: THE ANSWER CHOSEN').toHaveAttribute('data-mark', 'wrong');
  await expect(block.locator('[data-answer="2"]'), 'QUIZ: THE RIGHT ONE SAID').toContainText('Right answer');
  await expect(block.getByRole('status')).toContainText('Not quite');
  expect(await block.locator('[data-answer="2"]').evaluate((e) => getComputedStyle(e).opacity), 'QUIZ: ANSWERS STAY READABLE').toBe('1');
  await block.locator('[data-answer="2"]').click({ force: true });
  await expect(block.getByRole('status'), 'QUIZ: ANSWERED ONCE').toContainText('Not quite');
  await block.getByRole('button', { name: 'Next question' }).click();
  await expect(block.getByRole('heading', { name: 'Half of 8?' }), 'QUIZ: THE NEXT QUESTION TAKES THE FOCUS').toBeFocused();
  expect(asked.length).toBeGreaterThan(0);
  for (const a of asked) expect([a.get('f.section_id'), a.get('limit')], 'QUIZ: NARROWED').toEqual(['rs1', '100']);
});

test('the result by the quiz own share, a fresh start, and nothing sent', async ({ page }) => {
  // the quiz asks 75 for its trophy, the page 90
  const { block, sent } = await open(page, { trophy: 75 });
  await play(block, [2, 1, 1, 2]);
  await expect(block.locator('[data-result]'), 'QUIZ: ITS OWN SHARE').toHaveAttribute('data-result', 'trophy');
  await expect(block.locator('[data-score]')).toHaveText('3 right out of 4 (75%)');
  await block.getByRole('button', { name: 'Start again' }).click();
  await expect(block.getByRole('heading', { name: 'Half of 6?' })).toBeVisible();
  await expect(block.locator('[data-mark]'), 'QUIZ: STARTED AFRESH').toHaveCount(0);
  await play(block, [1, 2, 2, 1]);
  await expect(block.locator('[data-result]')).toHaveAttribute('data-result', 'retry');
  expect(sent, 'QUIZ: NOTHING SENT').toEqual([]);
});

test('without a share of its own the page one holds, and the page says it its way', async ({ page }) => {
  const { block } = await open(page);
  await play(block, [2, 1, 1, 2]);
  await expect(block.getByRole('heading', { name: 'You know your fractions' }), 'QUIZ: THE PAGE SHARE AND TEXT').toBeVisible();
});

test('a quiz without a question, and a failed read, say so', async ({ page }) => {
  const { block } = await open(page, { rows: [] });
  await expect(block.locator('[data-empty]')).toBeVisible();
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  const failed = await open(page, { status: 500 });
  await page.reload();
  await expect(failed.block.getByRole('alert'), 'QUIZ: A FAILED READ IS SAID').toBeVisible();
  await expect(failed.block.locator('[data-empty]')).toHaveCount(0);
});

test('another quiz: the one before is gone while its questions are asked for', async ({ page }) => {
  const { block } = await open(page, { slow: (of) => (of === 'rs2' ? 2000 : 0) });
  await block.locator('[data-answer="1"]').click();
  await page.evaluate(() => (location.hash = location.hash.replace('id=rs1', 'id=rs2')));
  await expect(page.locator('[data-node="detail"][data-record="rs2"]')).toBeVisible();
  await expect(block.getByText('Half of 6?'), 'QUIZ: THE ONE BEFORE, UNDER THE NEW ONE').toHaveCount(0, { timeout: 800 });
  await expect(block.getByRole('heading', { name: 'Of the other quiz' })).toBeVisible();
  await expect(block.locator('[data-mark]')).toHaveCount(0);
});

for (const [app, base, client] of [['the web', undefined, undefined], ['the native app', NATIVE, 'native-1.4']] as const)
  test(`${app}: a command elsewhere on the page leaves the quiz where it is, its result too`, async ({ page }) => {
    const { sent } = await open(page, { base, client, trophy: 75 });
    const block = base ? page.getByTestId('node-quiz') : page.locator('[data-node="quiz"]');
    const answer = async (name: string) => {
      await block.getByRole('button', { name, exact: true }).click();
      await block.getByRole('button', { name: /Next question|See the result/ }).click();
    };
    const command = async (n: number) => {
      await page.getByRole('button', { name: 'Hand in' }).first().click();
      // asked again in place first
      await (base ? page.getByRole('group', { name: 'Hand in' }) : page.getByRole('alertdialog')).getByRole('button', { name: 'Hand in' }).click();
      await expect.poll(() => sent.length).toBe(n);
    };
    await answer('3');
    await command(1);
    // while the page is read again, and once it has been
    for (const ms of [200, 1500]) {
      await page.waitForTimeout(ms);
      await expect(block.getByText('Question 2 of 4'), 'QUIZ: A COMMAND DOES NOT START IT AGAIN').toBeVisible({ timeout: 1 });
    }
    for (const a of ['4', '4.5', '1']) await answer(a);
    await command(2);
    for (const ms of [200, 1500]) {
      await page.waitForTimeout(ms);
      await expect(block.getByRole('heading', { name: 'Bravo, the trophy is yours' }), 'QUIZ: THE RESULT KEEPS ITS SHARE').toBeVisible({ timeout: 1 });
    }
  });

test('its record being read, or refused, is said: never that there are no questions', async ({ page }) => {
  const { block } = await open(page, { record: 500, recordAfter: 1500 });
  await expect(block).toBeVisible();
  await expect(block.locator('[data-empty]'), 'QUIZ: BEING READ IS NOT EMPTY').toHaveCount(0, { timeout: 1 });
  await expect(block.getByRole('alert'), 'QUIZ: ITS RECORD REFUSED IS SAID').toBeVisible();
  await expect(block.locator('[data-empty]')).toHaveCount(0);
});

test('focus is not taken on arrival, the result has it, and what is not asked is said', async ({ page }) => {
  const { block } = await open(page, { total: 6 });
  await expect(block.getByRole('heading', { name: 'Half of 6?' })).toBeVisible();
  await expect(block.getByRole('heading', { name: 'Half of 6?' }), 'QUIZ: NO FOCUS TAKEN ON ARRIVAL').not.toBeFocused();
  await expect(block.locator('[data-left-out]'), 'QUIZ: SAYS WHAT IS LEFT OUT').toHaveText('2 more questions are not asked');
  await play(block, [2, 1, 1, 2]);
  await expect(block.locator('[data-result] h3'), 'QUIZ: THE RESULT TAKES THE FOCUS').toBeFocused();
});

test('a phone: nothing wider than the screen, and every answer at least 44 px high', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const long = 'A long answer that says a great deal about fractions and about everything else as well '.repeat(3);
  const { block } = await open(page, { rows: [{ id: 'q1', comment: 'x'.repeat(120), attitude: long, section_id: '3', score: 1 }] });
  await block.locator('[data-answer="1"]').click();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'QUIZ: NO SIDEWAYS SCROLL').toBe(true);
  for (const b of await block.locator('.quiz-answer').all()) {
    expect((await b.boundingBox())!.height, 'QUIZ: AN ANSWER IS EASY TO TAP').toBeGreaterThanOrEqual(44);
    expect(await b.evaluate((e) => e.scrollHeight <= e.clientHeight + 1 && e.scrollWidth <= e.clientWidth + 1), 'QUIZ: A LONG ANSWER IS WHOLE').toBe(true);
  }
});

test('the native app asks it too, and scores it the same', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { sent } = await open(page, { base: NATIVE, client: 'native-1.4', trophy: 75 });
  const block = page.getByTestId('node-quiz');
  for (const [i, answer] of ['3', '4', '4.5', '1'].entries()) {
    const chosen = block.getByRole('button', { name: answer, exact: true });
    await chosen.click();
    if (i === 3) {
      // told as part of the answer, and choosing again changes nothing
      await expect(block.getByRole('button', { name: '1, Your answer' }), 'QUIZ NATIVE: THE MARK IS IN ITS NAME').toBeVisible();
      await block.getByRole('button', { name: '2, Right answer' }).click();
      await expect(block.getByText('Not quite'), 'QUIZ NATIVE: ANSWERED ONCE').toBeVisible();
    }
    await block.getByRole('button', { name: i < 3 ? 'Next question' : 'See the result' }).click();
  }
  await expect(block.getByTestId('quiz-trophy'), 'QUIZ NATIVE: THE SAME SCORE').toContainText('3 right out of 4 (75%)');
  await block.getByRole('button', { name: 'Start again' }).click();
  await expect(block.getByText('Half of 6?')).toBeVisible();
  await expect(block.getByText('Your answer'), 'QUIZ NATIVE: STARTED AFRESH').toHaveCount(0);
  expect(await page.evaluate(() => document.activeElement?.textContent), 'QUIZ NATIVE: THE NEXT QUESTION TAKES THE FOCUS').toBe('Half of 6?');
  expect(sent).toEqual([]);
});
