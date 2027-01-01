// G-RESP-3: filters on a phone. Below 768 px a filter panel (presentation auto) is a "Filters (n)" button that opens
// a bottom sheet over a scrim: the keyboard stays in the sheet, its widgets change a draft that is applied when the
// sheet closes (Apply, Escape, the scrim or the close button), Reset empties the draft, and focus goes back to the
// button. At 768 and 1440 px the panel stays inline. No sideways scroll at any width. The panel is added to
// oakridge's learners page in the compiled bundle; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const COHORTS = [
  { id: '00000000-0000-4000-8000-0000000c0001', name: 'Tuesday group' },
  { id: '00000000-0000-4000-8000-0000000c0002', name: 'Thursday group with a rather long name for a phone' },
];
const PANEL = {
  type: 'block',
  id: 'panel',
  block: 'filter-panel@1',
  props: {
    targets: ['list'],
    title: 'Find learners',
    more_after: 1,
    fields: [
      { field: 'level', kind: 'chips' },
      { field: 'group_id', kind: 'ref', query: 'q.cohorts.list', value: 'id', option_label: 'name' },
    ],
  },
};

const BAR = { type: 'block', id: 'bar', block: 'filter-bar@1', props: { targets: ['list'], title: 'Search learners', fields: ['level', 'status'] } };

async function setUp(page: Page, props: Record<string, unknown> = {}, bar = false, views: unknown[] = []) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(bar ? structuredClone(BAR) : { ...structuredClone(PANEL), props: { ...PANEL.props, ...props } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const filters: (string | null)[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {}, spans: ['today', 'this_week', 'this_month', 'last_days', 'next_days'] } });
    }
    if (kind === 'views') return json(route, 200, { items: views });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'cohort' && !id) return json(route, 200, { items: COHORTS, total: COHORTS.length, can: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      filters.push(u.searchParams.get('filter'));
      return json(route, 200, { items: [], total: 0, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return { filters, errs, last: () => JSON.parse(filters[filters.length - 1] ?? 'null') };
}

const sheetButton = (page: Page) => page.getByRole('button', { name: /Find learners/ });

for (const width of [375, 768, 1440] as const)
  test(`G-RESP-3 web: at ${width} px the filter panel is ${width < 768 ? 'a button and a sheet' : 'inline'}, with no sideways scroll`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    const api = await setUp(page);
    const panel = page.getByRole('region', { name: 'Find learners' });
    await expect(panel).toBeVisible();
    if (width < 768) {
      await expect(sheetButton(page), 'G-RESP-3: A FILTERS BUTTON BELOW 768 PX').toHaveAttribute('aria-haspopup', 'dialog');
      await expect(panel.getByRole('group', { name: 'Level' })).toHaveCount(0);
    } else {
      await expect(panel.getByRole('group', { name: 'Level' }), 'G-RESP-3: INLINE FROM 768 PX').toBeVisible();
      await expect(page.locator('[data-sheet]')).toHaveCount(0);
    }
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-RESP-3: NO SIDEWAYS SCROLL').toBe(o.client);
    expect(api.errs).toEqual([]);
  });

test('G-RESP-3 web: on a phone the sheet holds the keyboard, applies its draft on close and gives focus back', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page);
  const button = sheetButton(page);
  await button.focus();
  await page.keyboard.press('Enter');
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await expect(sheet, 'G-RESP-3: THE SHEET OPENS').toBeVisible();
  await expect(button).toHaveAttribute('aria-expanded', 'true');
  await expect(page.locator('[data-scrim]')).toBeVisible();
  // the sheet sits at the bottom of the screen, as wide as it
  await expect.poll(async () => { const b = (await sheet.boundingBox())!; return [Math.round(b.y + b.height), Math.round(b.width)]; }, { message: 'G-RESP-3: A BOTTOM SHEET' }).toEqual([800, 375]);
  // a choice changes the draft only: nothing is sent yet
  const before = api.filters.length;
  await sheet.getByRole('button', { name: 'middle' }).click();
  await expect(sheet.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'true');
  await page.waitForTimeout(150);
  expect(api.filters.length, 'G-RESP-3: THE DRAFT WAITS FOR CLOSE').toBe(before);
  // folded fields fold in the sheet too, and a select is as wide as the sheet (not its longest option)
  await sheet.getByText('More filters').click();
  const select = sheet.getByLabel('Group');
  const sw = (await select.boundingBox())!.width;
  expect(sw, 'G-RESP-3: FULL-WIDTH FIELDS').toBeGreaterThan(300);
  expect(sw).toBeLessThanOrEqual(375);
  // Tab stays inside the sheet
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press('Tab');
    expect(await sheet.evaluate((el) => el.contains(document.activeElement)), 'G-RESP-3: FOCUS STAYS IN THE SHEET').toBe(true);
  }
  await sheet.getByRole('button', { name: 'Apply' }).click();
  await expect(sheet).toHaveCount(0);
  await expect.poll(api.last, { message: 'G-RESP-3: APPLIED ON CLOSE' }).toEqual({ field: 'level', op: 'in', values: ['middle'] });
  await expect(button, 'G-RESP-3: FOCUS BACK ON THE BUTTON').toBeFocused();
  await expect(button, 'G-RESP-3: THE COUNT ON THE BUTTON').toContainText('1 set');
  await expect(button).toHaveAttribute('aria-expanded', 'false');
  // Escape closes and applies too; Reset empties the draft
  await page.keyboard.press('Enter');
  await expect(sheet).toBeVisible();
  await sheet.getByRole('button', { name: 'Clear' }).click();
  await expect(sheet.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'false');
  // Reset keeps focus in the sheet (a button that turns disabled would drop it, and Escape with it)
  await expect(sheet.getByRole('button', { name: 'Clear' })).toHaveAttribute('aria-disabled', 'true');
  expect(await sheet.evaluate((el) => el.contains(document.activeElement)), 'G-RESP-3: FOCUS STAYS AFTER RESET').toBe(true);
  await page.keyboard.press('Escape');
  await expect(sheet, 'G-RESP-3: ESCAPE CLOSES').toHaveCount(0);
  await expect.poll(api.last, { message: 'G-RESP-3: RESET APPLIED ON CLOSE' }).toBe(null);
  await expect(button).toBeFocused();
  await expect(button).not.toContainText('set');
  // the scrim closes it as well
  await button.click();
  await sheet.getByRole('button', { name: 'high' }).click();
  await page.locator('[data-scrim]').click({ position: { x: 10, y: 10 } });
  await expect(sheet, 'G-RESP-3: THE SCRIM CLOSES').toHaveCount(0);
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['high'] });
  expect(api.errs).toEqual([]);
});

// rev8 #74: in the sheet, words typed into a text field and then Escape (or the close button) are applied, as the
// sheet's other widgets are; the inline panel still sends text on Enter or leaving the field only.
test('G-RESP-3 web: words typed in the sheet are applied by Escape too', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page, { fields: [{ field: 'last_name', kind: 'text' }, { field: 'level', kind: 'chips' }] });
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  const before = api.filters.length;
  await sheet.getByRole('searchbox').fill('Mar');
  await page.waitForTimeout(150);
  expect(api.filters.length, 'G-RESP-3: TYPING SENDS NOTHING YET').toBe(before);
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await expect.poll(api.last, { message: 'G-RESP-3: TYPED WORDS APPLIED BY ESCAPE' }).toMatchObject({ field: 'last_name', value: 'Mar' });
  expect(api.errs).toEqual([]);
});

// G-PCW-49: in the sheet too, an exact text widget's hint says so, and a default one says "Contains…"
test('G-PCW-49 web: in the sheet a text widget\'s hint follows its operator', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page, { fields: [{ field: 'last_name', kind: 'text', op: 'eq' }, { field: 'first_name', kind: 'text' }] });
  // the server serves `eq` on last_name here, so the panel keeps the exact widget (a later route wins)
  await page.route('**/v1/meta/learner*', (route) => {
    const m: any = meta('learner');
    const operators = { ...(core.records?.learner?.operators ?? {}), last_name: ['contains', 'eq'] };
    return json(route, 200, { ...m, list: { ...m.list, operators, spans: ['today', 'this_week', 'this_month', 'last_days', 'next_days'] } });
  });
  await page.reload();
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await expect(sheet.locator('[data-field="last_name"] input'), 'G-PCW-49 sheet: THE EXACT HINT').toHaveAttribute('placeholder', 'Equal to…');
  await expect(sheet.locator('[data-field="first_name"] input')).toHaveAttribute('placeholder', 'Contains…');
  expect(api.errs).toEqual([]);
});

test('G-RESP-3 web: the inline panel still sends typed words on Enter only', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  const api = await setUp(page, { fields: [{ field: 'last_name', kind: 'text' }] });
  const box = page.locator('[data-node="panel"]').getByRole('searchbox');
  await expect(box).toBeVisible();
  await expect.poll(() => api.filters.length, { message: 'the first read is in' }).toBeGreaterThan(0);
  const before = api.filters.length;
  await box.fill('Mar');
  await page.waitForTimeout(200);
  expect(api.filters.length, 'G-RESP-3: INLINE TEXT WAITS FOR ENTER').toBe(before);
  await box.press('Enter');
  await expect.poll(api.last, { message: 'G-RESP-3: INLINE TEXT ON ENTER' }).toMatchObject({ field: 'last_name', value: 'Mar' });
});

// rev6 #78: a text field under "More filters" stays on screen while it is emptied and typed again.
test('G-RESP-3 web: a text field under More filters stays open while it is corrected', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page, { more_after: 1, fields: [{ field: 'level', kind: 'chips' }, { field: 'last_name', kind: 'text' }] });
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await sheet.getByText('More filters').click();
  const box = sheet.getByRole('searchbox');
  await box.pressSequentially('Martin', { delay: 30 });
  for (let i = 0; i < 6; i++) await box.press('Backspace');
  await expect(box, 'G-RESP-3: THE FIELD STAYS WHEN EMPTIED').toBeVisible();
  await box.pressSequentially('Dupont', { delay: 30 });
  await expect(box).toHaveValue('Dupont');
  await page.keyboard.press('Escape');
  await expect.poll(api.last, { message: 'G-RESP-3: THE CORRECTED WORDS ARE SENT' }).toMatchObject({ field: 'last_name', value: 'Dupont' });
});

// rev6 #78: keys typed with no pause are all kept, none lost or put back.
test('G-RESP-3 web: words typed fast in the sheet are kept whole', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page, { fields: [{ field: 'last_name', kind: 'text' }] });
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  const box = sheet.getByRole('searchbox');
  await box.pressSequentially('Dupont');
  await expect(box, 'G-RESP-3: FAST KEYS KEPT').toHaveValue('Dupont');
  await page.keyboard.press('Escape');
  await expect.poll(api.last, { message: 'G-RESP-3: FAST KEYS SENT WHOLE' }).toMatchObject({ field: 'last_name', value: 'Dupont' });
});

// rev6 #78 NIT 3: applied words are trimmed in the box too, as in the filter sent.
test('G-RESP-3 web: words applied from the sheet show trimmed when it opens again', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await setUp(page, { fields: [{ field: 'last_name', kind: 'text' }] });
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await sheet.getByRole('searchbox').fill('Mar ');
  await sheet.getByRole('button', { name: 'Apply' }).click();
  await expect(sheet).toHaveCount(0);
  await sheetButton(page).click();
  await expect(sheet.getByRole('searchbox'), 'G-RESP-3: APPLIED WORDS TRIMMED').toHaveValue('Mar');
});

test('G-RESP-3 web: presentation inline keeps the panel on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await setUp(page, { presentation: 'inline' });
  await expect(page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Level' }), 'G-RESP-3: INLINE AT EVERY WIDTH').toBeVisible();
});

test('G-RESP-3 web: presentation sheet makes a sheet on a wide screen too', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await setUp(page, { presentation: 'sheet' });
  await expect(sheetButton(page), 'G-RESP-3: SHEET AT EVERY WIDTH').toHaveAttribute('aria-haspopup', 'dialog');
});

for (const width of [375, 768, 1440] as const)
  test(`G-RESP-3 web: at ${width} px a filter bar ${width < 768 ? 'starts folded behind its title' : 'shows as it is'}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    const api = await setUp(page, {}, true);
    const bar = page.getByRole('form', { name: 'Search learners' });
    if (width < 768) {
      const fold = page.locator('[data-fold="bar"]');
      await expect(fold, 'G-RESP-3: A FOLDED FILTER BAR ON A PHONE').toBeVisible();
      await expect(fold).not.toHaveAttribute('open', '');
      await expect(bar).toBeHidden();
      await fold.locator('summary').click();
      await expect(bar, 'G-RESP-3: THE BAR UNFOLDS').toBeVisible();
    } else {
      await expect(bar).toBeVisible();
      await expect(page.locator('[data-fold]')).toHaveCount(0);
    }
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-RESP-3: NO SIDEWAYS SCROLL').toBe(o.client);
    expect(api.errs).toEqual([]);
  });

// g-resp-3 NIT 1: the width crossing 768 px while the sheet is open (a tablet turned) applies the draft, so the
// inline panel never shows values the list does not use.
test('G-RESP-3 web: a sheet that goes away when the screen widens applies its draft', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page);
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await sheet.getByRole('button', { name: 'middle' }).click();
  await expect(sheet.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'true');
  await page.setViewportSize({ width: 1024, height: 800 });
  await expect(sheet).toHaveCount(0);
  await expect(page.locator('[data-node] button[aria-pressed="true"]', { hasText: 'middle' }).first()).toBeVisible();
  await expect.poll(api.last, { message: 'G-RESP-3: THE DRAFT IS APPLIED WHEN THE SHEET GOES AWAY' }).toEqual({ field: 'level', op: 'in', values: ['middle'] });
});

// rev8 #71: a saved view's filter the panel cannot show (level ne high) is kept when the screen widens with the sheet
// shut, and when the sheet is opened and closed with nothing touched.
const NOT_HIGH = { field: 'level', op: 'ne', value: 'high' };
const VIEW = { id: 'v1', name: 'Not high school', role: null, mine: true, definition: { filter: NOT_HIGH }, degraded: [] };
test('G-RESP-3 web: a saved view the panel cannot show keeps its filter when the screen widens or an untouched sheet closes', async ({ page }) => {
  await page.setViewportSize({ width: 600, height: 800 });
  const api = await setUp(page, {}, false, [VIEW]);
  await page.locator('.saved-views select').selectOption('v1');
  await expect.poll(api.last, { message: 'G-RESP-3: THE VIEW IS READ' }).toEqual(NOT_HIGH);
  // opened and closed with nothing touched: the view's filter stays
  await sheetButton(page).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await expect(sheet).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await page.waitForTimeout(200);
  expect(api.last(), 'G-RESP-3: AN UNTOUCHED SHEET KEEPS THE VIEW').toEqual(NOT_HIGH);
  // wider with the sheet shut: the view's filter stays
  await page.setViewportSize({ width: 1024, height: 800 });
  await expect(page.getByRole('button', { name: /Find learners/ })).toHaveCount(0);
  await page.waitForTimeout(200);
  expect(api.last(), 'G-RESP-3: A WIDER SCREEN KEEPS THE VIEW').toEqual(NOT_HIGH);
  await expect(page.locator('.saved-views select')).toHaveValue('v1');
  expect(api.errs).toEqual([]);
});
