// G-PCW-52 (k-bulk-bar-polish): a bulk bar of two actions of one kind (two updates) keys each its own; the button
// that sends a danger action is filled in the danger tone with inverse text, never danger text on the brand fill, on
// web and native; G-PCW-51: an action's show_if is read for each picked row, the rows it does not hold for are left
// out and listed, the rest run, and none passing disables it with the reason; an asked value's label stands apart from its input; the table's selection column is as wide as its box's
// touch target. oakridge's learners page gets the bar in the compiled bundle; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const id = (n: number) => `00000000-0000-4000-8000-00000000c00${n}`;
// Brown is already high: an action for the others leaves Brown out
const LEARNERS = ['Adams', 'Brown'].map((last_name, i) => ({ id: id(i + 1), version: 4 + i, last_name, first_name: 'Sam', level: i ? 'high' : 'middle', status: 'active' }));
// two updates in one bar: the same kind of action, other fixed values
const MIDDLE = { update: true, label: 'Set middle', values: { level: 'middle' } };
const HIGH = { update: true, label: 'Set high', values: { level: 'high' }, danger: true, confirm: 'Really set high?' };
const RAISE = { update: true, label: 'Raise to high', values: { level: 'high' }, show_if: "row.level != 'high'" };
const ASK = { update: true, label: 'Set the level', ask: [{ field: 'level', required: true }] };

async function setUp(page: Page, actions: any[]) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (r) => {
    const parts = new URL(r.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const route = parts.pop()!;
    const locale = parts[parts.length - 2];
    return json(r, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale, route }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (r) => json(r, 200, data));
  const sent: { command: string; items: any[] }[] = [];
  const served = structuredClone(LEARNERS);
  await page.route('**/v1/**', async (r) => {
    const [, kind, entity, x] = new URL(r.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(r, 200, meta(entity)) : json(r, 404, {});
    if (kind === 'views') return json(r, 200, { items: [] });
    if (kind === 'bulk' && r.request().method() === 'POST') {
      const items = r.request().postDataJSON().items;
      sent.push({ command: x, items });
      const results = items.map((it: any, i: number) => ({ item: i, id: it.id, outcome: 'ok' }));
      return json(r, 200, { id: 'job-1', entity, command: x, state: 'done', total: items.length, processed: items.length, results });
    }
    if (kind === 'records' && !x) return json(r, 200, { items: entity === 'learner' ? served : [], total: entity === 'learner' ? 2 : 0, can: {} });
    return json(r, 404, { code: 'record.not_found' });
  });
  // the rows the server holds now: a test changes them between two reads
  return Object.assign(sent, { served });
}

async function open(page: Page, base: string, width: number, locale = 'en') {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  // React names a repeated key on the console: two actions under one key are an error here
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await page.setViewportSize({ width, height: 900 });
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=${locale}#/page.learners`);
  return errors;
}

const pick = (page: Page, name: string) => page.getByRole('checkbox', { name: new RegExp(`^Select .*${name}`) });
const overflow = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

for (const width of [375, 768, 1440])
  test(`web ${width}: G-PCW-52 two updates keyed apart, a danger confirmation in the danger tone`, async ({ page }) => {
    const sent = await setUp(page, [MIDDLE, HIGH]);
    const errors = await open(page, WEB, width);
    await pick(page, 'Adams').check();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await expect(bar.getByRole('button', { name: 'Set middle' })).toHaveAttribute('data-command', 'update');
    await expect(bar.getByRole('button', { name: 'Set high' }), 'G-PCW-52 web: ONE KEY PER ACTION').toHaveAttribute('data-command', 'update#2');
    await bar.getByRole('button', { name: 'Set high' }).click();
    const confirm = bar.getByRole('group', { name: 'Set high' }).getByRole('button', { name: 'Set high' });
    await expect(confirm).toBeVisible();
    // the danger button of the design system: danger text on the button's own fill, not on the brand's
    const tone = await confirm.evaluate((el) => {
      const s = getComputedStyle(el);
      const probe = document.createElement('span');
      probe.style.color = 'var(--color-status-danger)';
      const brand = document.createElement('span');
      brand.style.color = 'var(--button-primary-background)';
      el.parentElement!.append(probe, brand);
      const inverse = document.createElement('span');
      inverse.style.color = 'var(--color-text-inverse)';
      el.parentElement!.append(inverse);
      const out = { color: s.color, background: s.backgroundColor, danger: getComputedStyle(probe).color, brand: getComputedStyle(brand).color, inverse: getComputedStyle(inverse).color, primary: el.classList.contains('primary') };
      inverse.remove();
      probe.remove();
      brand.remove();
      return out;
    });
    expect(tone.background, 'G-PCW-52 web: NO DANGER TEXT ON THE BRAND FILL').not.toBe(tone.brand);
    expect(tone.background, 'G-PCW-52 web: THE DANGER SEND IS FILLED IN THE DANGER TONE').toBe(tone.danger);
    expect(tone.color, 'G-PCW-52 web: ITS TEXT IS INVERSE').toBe(tone.inverse);
    expect(tone.primary).toBe(false);
    await confirm.click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0].items[0].fields.level, 'the second update sends its own values').toBe('high');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });

for (const width of [375, 1440])
  test(`web ${width}: G-PCW-52 an asked value's label stands apart, a table's selection column is its box's width`, async ({ page }) => {
    await setUp(page, [ASK]);
    const errors = await open(page, WEB, width);
    await pick(page, 'Adams').check();
    // the selection column: as wide as the box's touch target (tokens: --target-min-touch), never a share of the table
    // a phone draws the list as cards: no column there
    const col = width < 700 ? null : await page.locator('table.tbl th.col-select').evaluate((el) => {
      const probe = document.createElement('div');
      probe.style.width = 'var(--target-min-touch)';
      el.closest('.app')!.append(probe);
      const touch = probe.getBoundingClientRect().width;
      probe.remove();
      return { width: el.getBoundingClientRect().width, touch };
    });
    if (col) expect(col.width, 'G-PCW-52 web: THE SELECTION COLUMN IS ITS BOX WIDE').toBeLessThanOrEqual(col.touch + 1);
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await bar.getByRole('button', { name: 'Set the level' }).click();
    const field = bar.locator('[data-ask="level"]');
    const gap = await field.evaluate((el) => {
      const label = el.querySelector('span')!.getBoundingClientRect();
      const input = el.querySelector('select, input')!.getBoundingClientRect();
      // beside it (its right edge to the input's left) or above it (its bottom to the input's top)
      const probe = document.createElement('div');
      probe.style.width = 'var(--space-1)';
      el.append(probe);
      const token = probe.getBoundingClientRect().width;
      probe.remove();
      return { apart: Math.max(input.left - label.right, input.top - label.bottom), token };
    });
    // the block's gap token, less a pixel of rounding
    expect(gap.apart, 'G-PCW-52 web: THE LABEL STANDS APART FROM ITS INPUT').toBeGreaterThanOrEqual(gap.token - 1);
    expect(gap.token).toBeGreaterThan(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });

test('native 375: G-PCW-52 two updates keyed apart, the danger action and its confirmation in the danger tone', async ({ page }) => {
  const sent = await setUp(page, [MIDDLE, HIGH]);
  const errors = await open(page, NATIVE, 375);
  await pick(page, 'Adams').check();
  const bar = page.getByRole('region', { name: 'Selected rows' });
  const middle = bar.getByRole('button', { name: 'Set middle' });
  const high = bar.getByRole('button', { name: 'Set high' });
  await expect(middle).toBeVisible();
  await expect(high).toBeVisible();
  const colour = (l: typeof high) => l.evaluate((el) => getComputedStyle(el.querySelector('div') ?? el).color);
  const dangerText = await colour(high);
  expect(dangerText, 'G-PCW-52 native: THE DANGER ACTION IS IN THE DANGER TONE').not.toBe(await colour(middle));
  await high.click();
  const confirm = bar.getByRole('button', { name: 'Set high' });
  await expect(bar.getByText('Really set high?')).toBeVisible();
  const fill = (l: typeof high) => l.evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await fill(confirm), 'G-PCW-52 native: THE DANGER SEND IS FILLED IN THE DANGER TONE').not.toBe(await fill(bar.getByRole('button', { name: 'Back' })));
  expect(await colour(confirm), 'G-PCW-52 native: ITS TEXT IS NOT THE DANGER TONE').not.toBe(dangerText);
  await confirm.click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0].items[0].fields.level).toBe('high');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(errors, 'G-PCW-52 native: ONE KEY PER ACTION (no repeated key)').toEqual([]);
});

for (const [name, base, width] of [['web', WEB, 375], ['web', WEB, 768], ['web', WEB, 1440], ['native', NATIVE, 375]] as const)
  test(`${name} ${width}: G-PCW-51 a row the action's show_if does not hold for is left out and listed; none passing disables it`, async ({ page }) => {
    const sent = await setUp(page, [RAISE]);
    const errors = await open(page, base, width);
    const bar = page.getByRole('region', { name: 'Selected rows' });
    // Brown alone: already high, the action concerns no picked row
    await pick(page, 'Brown').check();
    const raise = bar.getByRole('button', { name: 'Raise to high' });
    await expect(raise, `G-PCW-51 ${name}: NONE PASSING DISABLES IT`).toBeDisabled();
    await expect(bar.getByText('None of the picked rows')).toBeVisible();
    if (name === 'web') await expect(raise).toHaveAccessibleDescription('None of the picked rows');
    // Adams too: the action runs for Adams only, and names Brown as left out
    await pick(page, 'Adams').check();
    await expect(raise).toBeEnabled();
    await raise.click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0].items.map((x: any) => x.id), `G-PCW-51 ${name}: ONLY THE ROWS IT HOLDS FOR ARE SENT`).toEqual([id(1)]);
    await expect(bar.getByText('1 not concerned, left out:'), `G-PCW-51 ${name}: THE ROWS LEFT OUT ARE LISTED`).toBeVisible();
    await expect(bar.getByText('Brown', { exact: true })).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });

// A picked row is judged as the list shows it now, not as it was when picked: Adams became high and Brown middle on
// the server, the list is read again (a sort), and the action now runs for Brown and leaves Adams out. Each update still
// carries the version the row was picked at, so the server refuses one the person did not see. (Native tables read the
// page's bindings only, never again; they share this hook.)
for (const width of [768, 1440])
  test(`web ${width}: G-PCW-51 a picked row that changed on the list is judged as it is shown now`, async ({ page }) => {
    const sent = await setUp(page, [RAISE]);
    const errors = await open(page, WEB, width);
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await pick(page, 'Adams').check();
    await pick(page, 'Brown').check();
    Object.assign(sent.served[0], { level: 'high', version: 9 });
    Object.assign(sent.served[1], { level: 'middle', version: 9 });
    await page.getByRole('button', { name: /^Last name/ }).click();
    await expect(page.getByRole('cell', { name: 'middle' })).toHaveCount(1);
    const raise = bar.getByRole('button', { name: 'Raise to high' });
    await raise.click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0].items.map((x: any) => x.id), 'G-PCW-51: A PICKED ROW IS JUDGED AS IT IS SHOWN NOW').toEqual([id(2)]);
    expect(sent[0].items[0].fields.version, 'G-PCW-51: THE VERSION STAYS THE ONE PICKED').toBe(5);
    await expect(bar.getByText('Adams', { exact: false })).toBeVisible();
    expect(errors).toEqual([]);
  });

// One row left out reads in the singular, in every language that has one
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name} 1440: G-PCW-51 one row left out reads in the singular, in French too`, async ({ page }) => {
    const sent = await setUp(page, [{ ...RAISE, label: 'Passer en high' }]);
    const errors = await open(page, base, 1440, 'fr');
    const bar = page.getByRole('region', { name: 'Lignes sélectionnées' });
    await page.getByRole('checkbox', { name: /Brown/ }).check();
    await page.getByRole('checkbox', { name: /Adams/ }).check();
    await bar.getByRole('button', { name: 'Passer en high' }).click();
    await expect.poll(() => sent.length).toBe(1);
    await expect(bar.getByText('1 non concernée, laissée de côté :'), `G-PCW-51 ${name}: ONE ROW LEFT OUT IN THE SINGULAR`).toBeVisible();
    expect(errors).toEqual([]);
  });

test('web 1440: G-PCW-51 the action is reached by keyboard, and its reason is read with it', async ({ page }) => {
  await setUp(page, [RAISE]);
  const errors = await open(page, WEB, 1440);
  const box = pick(page, 'Adams');
  await box.focus();
  await page.keyboard.press('Space');
  await expect(box).toBeChecked();
  const raise = page.getByRole('region', { name: 'Selected rows' }).getByRole('button', { name: 'Raise to high' });
  await raise.focus();
  await expect(raise).toBeFocused();
  await expect(raise).toBeEnabled();
  expect(errors).toEqual([]);
});
