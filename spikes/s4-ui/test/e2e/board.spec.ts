// board@1 (k-assign-board-ui): who works with whom in a group session, proposed by the server and saved on the version it
// was shown (`GET` and `PUT /v1/occurrences/{id}/assignment`, mocked). A card moves by mouse (drag), keyboard (Tab to
// its "Move to" choice, arrow keys) or tap (native); a frozen part keeps its pupils; "Propose" asks again and drops the
// moves not saved; a refused save says why and keeps the moves. Web at 375, 768 and 1440 px, native at 375, no overflow.
import { expect, test, type Page, type Route } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, NATIVE, noErrors, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const NODE = parse(readFileSync(new URL('../../web/src/blocks/board/examples.yaml', import.meta.url), 'utf8')).cases[0].node;
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PEOPLE = [
  { id: 't1', first_name: 'Tom', last_name: 'Reed' },
  { id: 't2', first_name: 'Una', last_name: 'Vale' },
  { id: 't3', first_name: 'Ivo', last_name: 'Kern' },
  { id: 'p1', first_name: 'Ana', last_name: 'Martin' },
  { id: 'p2', first_name: 'Ben', last_name: 'Cole' },
  { id: 'p3', first_name: 'Cy', last_name: 'Dorn' },
  { id: 'p4', first_name: 'Di', last_name: 'Ross' },
  { id: 'p5', first_name: 'Eve', last_name: 'Lund' },
];
/** What the server proposes, whatever is stored: Tom's part has Eve (planned for it), Ana (his own pupil) and Ben;
 *  Una's has Cy; Ivo's report is signed (frozen) with Di. */
const PROPOSED: Record<string, { party_id: string; because: string }[]> = {
  o1: [{ party_id: 'p5', because: 'planned_for' }, { party_id: 'p1', because: 'usual_pair' }, { party_id: 'p2', because: 'even_load' }],
  o2: [{ party_id: 'p3', because: 'frequent_pair' }],
  o3: [{ party_id: 'p4', because: 'closed_part' }],
};
const OWNER: Record<string, string> = { o1: 't1', o2: 't2', o3: 't3' };
/** What is stored at first: Ben is with Una. */
const STORED = () => ({ o1: ['p5', 'p1'], o2: ['p3', 'p2'], o3: ['p4'] }) as Record<string, string[]>;

/** The save route (PUT, the second part of k-assign-auto), declared here as the routes manifest will: an `edit` on the
 *  group session, for the roles that read the proposal. */
const SAVE = { method: 'PUT', path: '/v1/occurrences/{id}/assignment', input: [], at: {}, preview: true, action: 'edit', entity: 'occurrence', declared: true };

type Opts = { base?: string; client?: string; locale?: string; save?: number; saveMs?: number; readOnly?: boolean; slowRead?: number; failRead?: number[]; cutRead?: number[]; cutSave?: boolean; truncated?: boolean; pageOf?: number; side?: boolean; namesMs?: number; namesFail?: boolean; columnNamesFail?: boolean; newcomer?: boolean; refresh?: boolean };

async function setUp(page: Page, o: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const node: any = structuredClone(NODE);
  const withSave = structuredClone(core) as any;
  if (!o.readOnly) {
    node.props.save = { call: 'occurrences.assignment_save' };
    withSave.calls['occurrences.assignment_save'] = SAVE;
    files.tenant.calls = [...files.tenant.calls, 'occurrences.assignment_save'];
    files.cedar.roles.coordinator.calls = [...files.cedar.roles.coordinator.calls, 'occurrences.assignment_save'];
  }
  // `side`: a list beside the board whose first read fails, so the page shows its Retry (a page refresh)
  const side = { type: 'block', id: 'side', block: 'table@2', props: { query: 'q.learners.list', page_size: 10, columns: [{ field: 'last_name' }] } };
  // `refresh`: a header above the board whose action reads the board again (k-list-refresh)
  const head = { type: 'block', id: 'head', block: 'widget-card@1', props: { variant: 'section', title: 'Pairs' }, actions: [{ refresh: ['board'], label: 'Read the board again', icon: 'refresh' }] };
  files.pages['page.split'] = { format: 'ui/1', id: 'page.split', route: '/split', title: 'Split', layout: { type: 'stack', id: 'root', children: [...(o.refresh ? [head] : []), node, ...(o.side ? [side] : [])] } };
  const { bundle, errors } = buildBundle(withSave, files);
  expect(errors).toEqual([]);
  const client = withSave.clients.find((c: any) => c.id === (o.client ?? 'web-1'))!;
  const locale = o.locale ?? 'en';
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries, calls: files.tenant.calls };
  await page.route(`**/docs/${TENANT}/${client.id}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale, route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const reads: string[] = [];
  let sideRead = 0;
  let namesReads = 0;
  const saves: { group: string; body: any }[] = [];
  // per group session: what is stored and its version; a save stores what it names, the planned pupil first
  const kept: Record<string, { version: number; now: Record<string, string[]> }> = { g1: { version: 3, now: STORED() }, g2: { version: 1, now: STORED() } };
  const answer = (g: string) => ({
    version: kept[g].version,
    // `newcomer`: from the second read on, Una's part holds a person not shown before
    parts: Object.keys(PROPOSED).map((x) => ({ occurrence_id: g === 'g2' ? `${x}b` : x, provider_id: OWNER[x], frozen: x === 'o3', now: o.newcomer && reads.length > 1 && x === 'o2' ? [...kept[g].now[x], 'p6'] : kept[g].now[x], pupils: PROPOSED[x] })),
    left: [],
    truncated: !!o.truncated,
  });
  await page.route('**/v1/**', async (route) => {
    const r = route.request();
    const u = new URL(r.url());
    const [, kind, entity] = u.pathname.split('/').filter(Boolean);
    const m = /^\/v1\/occurrences\/(g[12])\/assignment$/.exec(u.pathname);
    if (m) {
      const g = m[1];
      if (r.method() === 'GET') {
        reads.push(g);
        const n = reads.length;
        if (n === o.slowRead) await new Promise((res) => setTimeout(res, 800));
        if (o.failRead?.includes(n)) return json(route, 500, { code: 'internal.error', params: {} });
        // the connection cut: the call throws in the page
        if (o.cutRead?.includes(n)) return route.abort('failed');
        return json(route, 200, answer(g));
      }
      const body = r.postDataJSON();
      saves.push({ group: g, body });
      if (o.saveMs) await new Promise((res) => setTimeout(res, o.saveMs));
      if (o.cutSave) return route.abort('failed');
      if (o.save) return json(route, o.save, o.save === 409 ? { code: 'record.stale', params: {} } : {});
      for (const part of body.parts) {
        const at = part.occurrence_id.replace(/b$/, '');
        const planned = PROPOSED[at].filter((x) => x.because === 'planned_for').map((x) => x.party_id);
        kept[g].now[at] = [...planned, ...part.pupils.filter((p: string) => !planned.includes(p))];
      }
      kept[g].version++;
      return json(route, 200, answer(g));
    }
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'learner') {
      // the server's filter on ids, and its page: at most `pageOf` rows a read where given
      const filter = u.searchParams.get('filter');
      const ids: string[] | null = filter && filter.includes('"in"') ? (JSON.stringify(JSON.parse(filter)).match(/"values":\[([^\]]*)\]/)?.[1].match(/"([^"]+)"/g)?.map((x) => x.slice(1, -1)) ?? []) : null;
      if (o.side && !ids && !sideRead++) return json(route, 500, { code: 'internal.error', params: {} });
      if (ids) namesReads++;
      if (ids && o.namesFail) return json(route, 500, { code: 'internal.error', params: {} });
      // the columns' names alone (the tutors, t…) cannot be read
      if (ids && o.columnNamesFail && ids.every((x) => x.startsWith('t'))) return json(route, 500, { code: 'internal.error', params: {} });
      if (ids && o.namesMs) await new Promise((res) => setTimeout(res, o.namesMs));
      const all = ids ? [...PEOPLE, { id: 'p6', first_name: 'Fay', last_name: 'Ott' }].filter((p) => ids.includes(p.id)) : PEOPLE;
      const offset = Number(u.searchParams.get('offset') ?? 0);
      const size = Math.min(Number(u.searchParams.get('limit') ?? 50), o.pageOf ?? 50);
      return json(route, 200, { items: all.slice(offset, offset + size), total: all.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errs.push(m.text()));
  await page.goto(`${o.base ?? WEB}/?tenant=${TENANT}&roles=coordinator&client=${client.id}&locale=${locale}#/page.split?id=g1`);
  const block = o.base ? page.getByTestId('node-board') : page.locator('[data-node="board"]');
  if (!o.failRead?.includes(1) && !o.cutRead?.includes(1) && !o.namesMs && !o.namesFail && !o.columnNamesFail) await expect(block.getByText('Tom Reed').first(), 'BOARD: THE BOARD IS SHOWN').toBeVisible();
  return { block, reads, saves, errs, kept, names: () => namesReads };
}

const noOverflow = async (page: Page, width: number) => {
  const o = await horizontalOverflow(page);
  expect(o.scroll, `no horizontal overflow at ${width}`).toBeLessThanOrEqual(o.client);
};
const column = (block: any, id: string) => block.locator(`[data-column="${id}"]`);

const focused = (l: any) => l.evaluate((e: Element) => e === document.activeElement);
async function tabTo(page: Page, l: any) {
  for (let i = 0; i < 40 && (await l.count()) > 0 && !(await focused(l)); i++) await page.keyboard.press('Tab');
}

for (const width of [375, 768, 1440] as const)
  test(`BOARD web ${width}: it opens on what is stored, a move by keyboard keeps the focus, and the save stays`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { block, reads, saves, errs } = await setUp(page);
    // as stored: Ben with Una; each part named by its tutor; a reason where the proposal agrees
    await expect(block.getByRole('region', { name: 'Tom Reed' }), 'BOARD: A COLUMN IS NAMED BY ITS TUTOR').toBeVisible();
    await expect(column(block, 'o2').locator('[data-card="p2"]'), 'BOARD: IT OPENS ON WHAT IS STORED').toBeVisible();
    await expect(column(block, 'o1').locator('[data-card="p1"]'), 'BOARD: WHY IT IS THERE').toContainText('Their own tutor');
    await expect(column(block, 'o3'), 'BOARD: A SIGNED PART SAYS SO').toContainText('Fixed: its cards stay');
    await expect(column(block, 'o3').locator('select'), 'BOARD: A SIGNED PART KEEPS ITS PUPILS').toHaveCount(0);
    await expect(column(block, 'o1').locator('[data-card="p5"] select'), 'BOARD: THE PLANNED PUPIL STAYS').toHaveCount(0);
    const save = block.getByRole('button', { name: 'Save' });
    await expect(save, 'nothing to save yet').toBeDisabled();
    await noOverflow(page, width);
    // by keyboard only: Tab reaches Ana's choice; an arrow key moves her to Una's part, and the focus stays on it
    const ana = block.getByRole('combobox', { name: 'Ana Martin: put in' });
    await tabTo(page, ana);
    await expect(ana, 'BOARD: TAB REACHES A CARD').toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: THE KEYBOARD MOVES A CARD').toBeVisible();
    await expect(ana, 'BOARD: THE FOCUS STAYS ON THE MOVED CARD').toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(column(block, 'left').locator('[data-card="p1"]'), 'BOARD: THE KEYS GO ON FROM THERE').toBeVisible();
    await page.keyboard.press('ArrowUp');
    await expect(column(block, 'o2').locator('[data-card="p1"]')).toBeVisible();
    await expect(block.getByRole('status')).toHaveText('Changes not saved');
    await tabTo(page, save);
    await expect(save).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(() => saves.map((x) => x.body), { message: 'BOARD: THE SAVE SENDS EVERY OPEN PART ON THE VERSION SHOWN' }).toEqual([
      { version: 3, parts: [{ occurrence_id: 'o1', pupils: ['p5'] }, { occurrence_id: 'o2', pupils: ['p3', 'p2', 'p1'] }] },
    ]);
    await expect(block.getByRole('status'), 'BOARD: SAVED, AND READ AGAIN').toHaveText('Saved');
    await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: WHAT WAS SAVED STAYS').toBeVisible();
    await expect(save).toBeDisabled();
    expect(reads.length).toBe(2);
    await noOverflow(page, width);
    noErrors(errs);
  });

test('BOARD web 768: "Propose" puts the proposal in place of the moves not saved, and it can be saved as it is', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, reads, saves } = await setUp(page);
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Not placed yet' });
  await block.getByRole('button', { name: 'Propose' }).click();
  await expect(column(block, 'o1').locator('[data-card="p2"]'), 'BOARD: PROPOSE PUTS THE PROPOSAL IN PLACE').toBeVisible();
  await expect(column(block, 'o1').locator('[data-card="p1"]')).toBeVisible();
  await expect(column(block, 'o1').locator('[data-card="p2"]')).toContainText('Fewest pupils');
  const save = block.getByRole('button', { name: 'Save' });
  await expect(save, 'BOARD: THE PROPOSAL CAN BE SAVED AS IT IS').toBeEnabled();
  await save.click();
  await expect.poll(() => saves.map((x) => x.body)).toEqual([{ version: 3, parts: [{ occurrence_id: 'o1', pupils: ['p5', 'p1', 'p2'] }, { occurrence_id: 'o2', pupils: ['p3'] }] }]);
  await expect(block.getByRole('status')).toHaveText('Saved');
  await expect(column(block, 'o1').locator('[data-card="p2"]'), 'BOARD: WHAT WAS SAVED STAYS').toBeVisible();
  expect(reads.length).toBe(3);
});

test('BOARD web 1440: a card dragged by mouse to another part, and to "not placed"; never into a signed part', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { block, saves } = await setUp(page);
  await column(block, 'o1').locator('[data-card="p1"]').dragTo(column(block, 'o2'));
  await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: THE MOUSE MOVES A CARD').toBeVisible();
  await column(block, 'o2').locator('[data-card="p3"]').dragTo(column(block, 'left'));
  await expect(column(block, 'left').locator('[data-card="p3"]'), 'BOARD: A CARD CAN BE PLACED NOWHERE').toBeVisible();
  await column(block, 'o2').locator('[data-card="p2"]').dragTo(column(block, 'o3'));
  await expect(column(block, 'o2').locator('[data-card="p2"]'), 'BOARD: A SIGNED PART TAKES NO CARD').toBeVisible();
  await expect(column(block, 'o1').locator('[data-card="p5"]')).toHaveAttribute('draggable', 'false');
  await block.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves.map((x) => x.body)).toEqual([{ version: 3, parts: [{ occurrence_id: 'o1', pupils: ['p5'] }, { occurrence_id: 'o2', pupils: ['p2', 'p1'] }] }]);
});

test('BOARD web 1440: no card moves while a save is on its way', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { block, saves } = await setUp(page, { saveMs: 800 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.locator('select'), 'BOARD: NOTHING MOVES DURING A SAVE').toHaveCount(0);
  await expect(block.getByRole('status')).toHaveText('Saved');
  await expect(block.locator('select').first()).toBeVisible();
  expect(saves.length).toBe(1);
});

test('BOARD web 375: a save the server refuses says why and keeps the moves', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block } = await setUp(page, { save: 409 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Not placed yet' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A REFUSED SAVE SAYS SO').toBeVisible();
  await expect(column(block, 'left').locator('[data-card="p1"]'), 'BOARD: THE MOVES STAY').toBeVisible();
  await expect(block.getByRole('button', { name: 'Save' })).toBeEnabled();
  await noOverflow(page, 375);
});

test('BOARD web 768: a read that fails keeps the board; a first read that fails can be tried again', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { failRead: [1, 3] });
  await block.getByRole('button', { name: 'Retry' }).click();
  await expect(column(block, 'o1').locator('[data-card="p1"]'), 'BOARD: TRY AGAIN READS AGAIN').toBeVisible();
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Propose' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A FAILED READ SAYS SO BESIDE THE BOARD').toBeVisible();
  await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: A FAILED READ KEEPS THE BOARD').toBeVisible();
});

test('BOARD web 768: a cut connection is said at each step, and the cards move again', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  // the first read cut: the block says so, and the page's Retry reads it
  const { block } = await setUp(page, { cutRead: [1, 3], cutSave: true });
  await expect(block.getByRole('button', { name: 'Retry' }), 'BOARD: A CUT FIRST READ IS SAID, WITH RETRY').toBeVisible();
  await block.getByRole('button', { name: 'Retry' }).click();
  await expect(column(block, 'o1').locator('[data-card="p1"]'), 'BOARD: A CUT FIRST READ CAN BE TRIED AGAIN').toBeVisible();
  // a proposal cut: said, and nothing stays locked
  await block.getByRole('button', { name: 'Propose' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A CUT PROPOSAL IS SAID').toContainText('Nothing could be suggested.');
  const ana = block.getByRole('combobox', { name: 'Ana Martin: put in' });
  await expect(ana, 'BOARD: CARDS MOVE AGAIN AFTER A CUT PROPOSAL').toBeEnabled();
  // a save cut: said, the moves kept
  await ana.selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A CUT SAVE IS SAID NOT CERTAIN').toContainText('It is not certain that the board was saved');
  await expect(block.getByRole('status'), 'BOARD: A CUT SAVE IS NEVER SAID UNSAVED').toHaveText('');
  await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: A CUT SAVE KEEPS THE MOVES').toBeVisible();
  await expect(block.getByRole('combobox', { name: 'Ana Martin: put in' })).toBeEnabled();
});

test('BOARD web 768: a save accepted whose read after it fails says it is saved, and nothing moves until it is read', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, saves } = await setUp(page, { failRead: [2] });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('status'), 'BOARD: AN ACCEPTED SAVE IS SAID SAVED').toHaveText('Saved. Read the board again to go on.');
  await expect(block.getByRole('alert'), 'BOARD: THE READ AFTER A SAVE HAS ITS OWN WORDS').toHaveText(/The board could not be read again\./);
  await expect(block.getByRole('alert')).not.toContainText('not saved');
  await expect(block.getByRole('button', { name: 'Save' }), 'BOARD: NO SECOND SAVE ON AN OLD VERSION').toBeDisabled();
  await expect(block.locator('select'), 'BOARD: NOTHING MOVES UNTIL THE BOARD IS READ').toHaveCount(0);
  await block.getByRole('button', { name: 'Read again' }).focus();
  await page.keyboard.press('Enter');
  await expect(block.getByRole('status')).toHaveText('Saved');
  await expect(block.getByRole('button', { name: 'Propose' }), 'BOARD: THE FOCUS STAYS IN THE BOARD AFTER READ AGAIN').toBeFocused();
  await expect(column(block, 'o2').locator('[data-card="p1"]')).toBeVisible();
  await block.getByRole('combobox', { name: 'Ben Cole: put in' }).selectOption({ label: 'Tom Reed' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves.map((x) => x.body.version), { message: 'BOARD: THE NEXT SAVE IS ON THE NEW VERSION' }).toEqual([3, 4]);
});

test('BOARD web 768: a refusal is said in its own words, and Save waits for a proposal on its way', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { save: 409, slowRead: 2 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Propose' }).click();
  await expect(block.getByRole('button', { name: 'Save' }), 'BOARD: NO SAVE WHILE A PROPOSAL IS ON ITS WAY').toBeDisabled();
  await expect(block.getByRole('button', { name: 'Propose' })).toBeEnabled();
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Not placed yet' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A STALE SAVE SAYS WHY').toHaveText('The board was not saved. Someone else changed it since you opened it; read it again and redo your change.');
  await expect(block.getByRole('button', { name: 'Read again' })).toBeVisible();
});

for (const [base, client] of [[WEB, 'web-1'], [NATIVE, 'native-1.4']] as const)
  test(`BOARD ${client} 375: a signed part and an incomplete history are said`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 900 });
    const { block } = await setUp(page, client === 'web-1' ? { truncated: true } : { base, client, truncated: true });
    await expect(block.getByText('These suggestions may rest on an incomplete history.'), `BOARD ${client.toUpperCase()}: AN INCOMPLETE HISTORY IS SAID`).toBeVisible();
    await expect(block.getByText('Fixed: its cards stay where they are.'), `BOARD ${client.toUpperCase()}: A SIGNED PART SAYS ITS CARDS STAY`).toBeVisible();
    await noOverflow(page, 375);
  });

test('BOARD web 768: names past the first page of the names list are named', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  // the names list serves 2 rows a read: the board reads the ids it shows, page by page
  const { block } = await setUp(page, { pageOf: 2 });
  for (const name of ['Tom Reed', 'Una Vale', 'Ivo Kern', 'Ana Martin', 'Ben Cole', 'Cy Dorn', 'Di Ross', 'Eve Lund'])
    await expect(block, `BOARD: ${name.toUpperCase()} IS NAMED PAST THE FIRST PAGE`).toContainText(name);
  await expect(block, 'BOARD: NOBODY READS UNNAMED').not.toContainText('Unnamed');
});

test('BOARD web 768: a normal save says Saved, never that the board must be read again', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { slowRead: 2 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  const status = block.getByRole('status');
  await block.getByRole('button', { name: 'Save' }).click();
  // while the read after the save is on its way (800 ms)
  await page.waitForTimeout(300);
  // read at once, not waited for: the read after the save is still on its way
  expect([await status.textContent(), await block.getByRole('button', { name: 'Read again' }).count()], 'BOARD: NO READ AGAIN WHILE THE READ AFTER A SAVE IS ON ITS WAY').toEqual(['Saved', 0]);
  await expect(status).toHaveText('Saved');
});

test("BOARD web 768: the page's Retry reads a saved board that could not be read again", async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, reads } = await setUp(page, { failRead: [2], side: true });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('status')).toHaveText('Saved. Read the board again to go on.');
  // the list beside it failed at first: its Retry refreshes the page
  await page.locator('[data-node="side"]').getByRole('button', { name: 'Retry' }).click();
  await expect.poll(() => reads.length, { message: "BOARD: THE PAGE'S RETRY READS AN UNREAD BOARD" }).toBe(3);
  await expect(block.getByRole('status')).toHaveText('Saved');
  await expect(block.getByRole('combobox', { name: 'Ben Cole: put in' })).toBeEnabled();
});

test('BOARD native 375: a failed step, Read again, a saved board not read, and Save waiting for a suggestion', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block, saves } = await setUp(page, { base: NATIVE, client: 'native-1.4', failRead: [3], slowRead: 2 });
  // a suggestion on its way: Save waits
  await block.getByRole('button', { name: 'Ana Martin' }).click();
  await block.getByRole('button', { name: 'Ana Martin: put in Una Vale' }).click();
  await block.getByRole('button', { name: 'Propose' }).click();
  await expect(block.getByRole('button', { name: 'Save' }), 'BOARD NATIVE: NO SAVE WHILE A SUGGESTION IS ON ITS WAY').toBeDisabled();
  // the suggestion is there; a move and a save, whose read after it fails
  await block.getByRole('button', { name: 'Ana Martin' }).click();
  await block.getByRole('button', { name: 'Ana Martin: put in Una Vale' }).click();
  await block.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves.length).toBe(1);
  await expect(block.getByText('Saved. Read the board again to go on.'), 'BOARD NATIVE: A SAVED BOARD NOT READ IS SAID').toBeVisible();
  await expect(block.getByRole('alert'), 'BOARD NATIVE: A FAILED STEP IS SAID').toContainText('The board could not be read again.');
  await block.getByRole('button', { name: 'Read again' }).click();
  await expect(block.getByText('Saved', { exact: true }), 'BOARD NATIVE: READ AGAIN READS THE BOARD').toBeVisible();
  await expect(block.getByRole('button', { name: 'Read again' })).toHaveCount(0);
  await noOverflow(page, 375);
});

test('BOARD web 768: a save answered by a gateway is not certain either', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { save: 504 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('alert'), 'BOARD: A GATEWAY TIMEOUT IS NOT CERTAIN').toContainText('It is not certain that the board was saved');
  await expect(block.getByRole('alert')).not.toContainText('was not saved');
});

test('BOARD web 768: a name on its way is not "Unnamed"', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { namesMs: 1500 });
  await expect(block.locator('[data-card="p1"]').first()).toBeVisible();
  await expect(block, 'BOARD: A NAME ON ITS WAY IS NOT UNNAMED').not.toContainText('Unnamed', { timeout: 500 });
  await expect(block).toContainText('Ana Martin');
});

test('BOARD web 768: names that could not be read are said', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { namesFail: true });
  await expect(block.getByText('Some names could not be read.'), 'BOARD: NAMES NOT READ ARE SAID').toBeVisible();
  await expect(block).toContainText('Unnamed');
});

test('BOARD web 768: the columns\' names alone not read are said', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { columnNamesFail: true });
  await expect(block).toContainText('Ana Martin');
  await expect(block.getByText('Some names could not be read.'), 'BOARD: THE COLUMNS\' NAMES NOT READ ARE SAID').toBeVisible();
});

test('BOARD native 375: names that could not be read are said', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block } = await setUp(page, { base: NATIVE, client: 'native-1.4', namesFail: true });
  await expect(block.getByText('Some names could not be read.'), 'BOARD NATIVE: NAMES NOT READ ARE SAID').toBeVisible();
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
});

test('BOARD web 768: the names read stay while the board reads them again', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { namesMs: 1200, newcomer: true });
  await expect(block).toContainText('Ana Martin');
  // a save reads the board again, which now holds a person not shown before: their name is read, and those read so far
  // stay meanwhile
  await block.getByRole('combobox', { name: 'Ben Cole: put in' }).selectOption({ label: 'Tom Reed' });
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.locator('[data-card="p6"]').first()).toBeVisible();
  expect(await block.textContent(), 'BOARD: THE NAMES READ STAY WHILE READ AGAIN').toContain('Ana Martin');
  await expect(block, 'BOARD: A NEWCOMER IS NAMED').toContainText('Fay Ott');
});

test('BOARD native 375: a cut save is not certain, never unsaved', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block } = await setUp(page, { base: NATIVE, client: 'native-1.4', cutSave: true });
  await block.getByRole('button', { name: 'Ana Martin' }).click();
  await block.getByRole('button', { name: 'Ana Martin: put in Una Vale' }).click();
  await block.getByRole('button', { name: 'Save' }).click();
  await expect(block.getByRole('alert'), 'BOARD NATIVE: A CUT SAVE IS NOT CERTAIN').toContainText('It is not certain that the board was saved');
  await expect(block.getByText('Changes not saved'), 'BOARD NATIVE: A CUT SAVE IS NEVER SAID UNSAVED').toHaveCount(0);
});

test('BOARD native 375: a normal save never asks to read again', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block } = await setUp(page, { base: NATIVE, client: 'native-1.4', slowRead: 2 });
  await block.getByRole('button', { name: 'Ana Martin' }).click();
  await block.getByRole('button', { name: 'Ana Martin: put in Una Vale' }).click();
  await block.getByRole('button', { name: 'Save' }).click();
  await page.waitForTimeout(300);
  expect([await block.getByText('Saved. Read the board again to go on.').count(), await block.getByRole('button', { name: 'Read again' }).count()], 'BOARD NATIVE: NO READ AGAIN AFTER A NORMAL SAVE').toEqual([0, 0]);
  await expect(block.getByText('Saved', { exact: true })).toBeVisible();
});

test('BOARD web 768: another record while a save is on its way shows that record\'s board', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block } = await setUp(page, { saveMs: 800 });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  await block.getByRole('button', { name: 'Save' }).click();
  await page.evaluate(() => (location.hash = '#/page.split?id=g2'));
  await expect(column(block, 'o1b').locator('[data-card="p1"]'), 'BOARD: ANOTHER RECORD SHOWS ITS OWN BOARD').toBeVisible();
  await page.waitForTimeout(1000);
  await expect(column(block, 'o1b').locator('[data-card="p1"]'), 'BOARD: THE SAVE OF ANOTHER RECORD CHANGES NOTHING HERE').toBeVisible();
  await expect(block.getByRole('status')).toHaveText('');
});

test('BOARD web 768: an answer that comes late never replaces the one asked after it', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  // the second read (the first "Propose") answers late; by then the person asked again and moved Ana
  const { block, reads } = await setUp(page, { slowRead: 2 });
  const propose = block.getByRole('button', { name: 'Propose' });
  await propose.click();
  await propose.click();
  await expect.poll(() => reads.length).toBe(3);
  // while a proposal is on its way nothing moves; once it is there, Ana is moved
  const ana = block.getByRole('combobox', { name: 'Ana Martin: put in' });
  await ana.selectOption({ label: 'Not placed yet' });
  await page.waitForTimeout(1200);
  await expect(column(block, 'left').locator('[data-card="p1"]'), 'BOARD: THE LAST ANSWER COUNTS').toBeVisible();
});

test('BOARD native 375: a card tapped, then where it goes, then saved', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const { block, saves, errs } = await setUp(page, { base: NATIVE, client: 'native-1.4' });
  await expect(block.getByText('Their own tutor').first(), 'BOARD NATIVE: WHY IT IS THERE').toBeVisible();
  await expect(block.getByTestId('board-card-p4').getByRole('button'), 'BOARD NATIVE: A SIGNED PART KEEPS ITS PUPILS').toHaveCount(0);
  await expect(block.getByTestId('board-card-p5').getByRole('button'), 'BOARD NATIVE: THE PLANNED PUPIL STAYS').toHaveCount(0);
  await block.getByRole('button', { name: 'Ana Martin' }).click();
  await block.getByRole('button', { name: 'Ana Martin: put in Una Vale' }).click();
  await expect(block.getByTestId('board-column-o2').getByTestId('board-card-p1'), 'BOARD NATIVE: A TAP MOVES A CARD').toBeVisible();
  await expect(block.getByTestId('board-card-p1'), 'BOARD NATIVE: THE MOVED CARD HOLDS THE FOCUS').toBeFocused();
  await block.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saves.map((x) => x.body), { message: 'BOARD NATIVE: THE SAME SAVE' }).toEqual([{ version: 3, parts: [{ occurrence_id: 'o1', pupils: ['p5'] }, { occurrence_id: 'o2', pupils: ['p3', 'p2', 'p1'] }] }]);
  await expect(block.getByText('Saved')).toBeVisible();
  await expect(block.getByTestId('board-column-o2').getByTestId('board-card-p1'), 'BOARD NATIVE: WHAT WAS SAVED STAYS').toBeVisible();
  await noOverflow(page, 375);
  noErrors(errs);
});

test('BOARD web 1440, in French: the texts of the board', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { block } = await setUp(page, { locale: 'fr' });
  await expect(block.getByRole('button', { name: 'Proposer' }), 'BOARD FR: ITS BUTTONS').toBeVisible();
  await expect(block.getByRole('combobox', { name: 'Ana Martin : placer dans' })).toBeVisible();
  await expect(column(block, 'o1').locator('[data-card="p1"]')).toContainText('Son tuteur habituel');
});

test('BOARD web 1440: without a save, or for a reader who may not save, the board is read only', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { block, saves } = await setUp(page, { readOnly: true });
  await expect(column(block, 'o1').locator('[data-card="p1"]')).toContainText('Their own tutor');
  await expect(block.getByRole('button', { name: 'Save' }), 'BOARD: NO SAVE, NO SAVE BUTTON').toHaveCount(0);
  await expect(block.locator('select'), 'BOARD: NOTHING TO MOVE').toHaveCount(0);
  await expect(block.locator('[draggable="true"]')).toHaveCount(0);
  await expect(block.getByRole('button', { name: 'Propose' })).toBeVisible();
  expect(saves).toEqual([]);
});

test('BOARD web 768: a refresh naming the board reads what is stored again, and its names', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, reads, kept, names, errs } = await setUp(page, { refresh: true });
  const before = names();
  // stored meanwhile, elsewhere: Ben is back with Tom
  kept.g1 = { version: 4, now: { ...STORED(), o1: ['p5', 'p1', 'p2'], o2: ['p3'] } };
  await page.getByRole('button', { name: 'Read the board again' }).click();
  await expect.poll(() => reads.length, { message: 'BOARD: A REFRESH READS THE STORED BOARD AGAIN' }).toBe(2);
  await expect(column(block, 'o1').locator('[data-card="p2"]'), 'BOARD: WHAT IS STORED NOW IS SHOWN').toBeVisible();
  await expect.poll(names, { message: 'BOARD: A REFRESH READS THE NAMES AGAIN' }).toBeGreaterThan(before);
  noErrors(errs);
});

test('BOARD web 768: the board is locked while a refresh reads it, so no move is lost to its answer', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, reads } = await setUp(page, { refresh: true, slowRead: 2 });
  await page.getByRole('button', { name: 'Read the board again' }).click();
  // while the read is on its way (800 ms)
  await expect.poll(() => reads.length).toBe(2);
  const pick = block.getByRole('combobox', { name: 'Ana Martin: put in' });
  await expect(pick.locator('option', { hasText: 'Una Vale' }), 'BOARD: NO MOVE WHILE A REFRESH READS THE BOARD').toHaveCount(0);
  // the answer is in: moves are offered again, and nothing was dropped on the way
  await expect(pick.locator('option', { hasText: 'Una Vale' })).toHaveCount(1);
  await expect(block.getByRole('status')).not.toHaveText('Changes not saved');
});

test('BOARD web 768: a refresh never drops a move not saved', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const { block, reads, names } = await setUp(page, { refresh: true });
  await block.getByRole('combobox', { name: 'Ana Martin: put in' }).selectOption({ label: 'Una Vale' });
  const before = names();
  await page.getByRole('button', { name: 'Read the board again' }).click();
  await expect.poll(names, { message: 'BOARD: A REFRESH READS THE NAMES OF A BOARD WITH MOVES NOT SAVED' }).toBeGreaterThan(before);
  expect(reads.length, 'BOARD: A BOARD WITH A MOVE NOT SAVED IS NOT READ AGAIN').toBe(1);
  await expect(column(block, 'o2').locator('[data-card="p1"]'), 'BOARD: THE MOVE STAYS').toBeVisible();
  await expect(block.getByRole('status')).toHaveText('Changes not saved');
});
