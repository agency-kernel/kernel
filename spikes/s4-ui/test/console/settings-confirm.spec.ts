import { expect, test, type Page } from '@playwright/test';
import { LIVE, open } from './console.ts';

// A list whose new entries are confirmed by name (ADR 041), against the answers of crates/server/src/settings.rs: saved
// at once with `PUT /v1/settings`, never through the draft, which cannot confirm.
const KEY = 'crm.sensitive_fields';
const item = (tenant: string[] | null) => ({ key: KEY, type: 'text_list', label: 'Sensitive fields sent', secret: false, confirm: true, pairs: false, value: tenant ?? [], source: tenant ? 'tenant' : 'platform', default: [], levels: { platform: null, pack: null, targeted: [], tenant }, ceiling: null, min: null, max: null, options: ['birth_date', 'gender', 'support_kind'], can_edit: true, org_unit_overrides: 0, group: { id: 'crm', label: 'CRM', order: 1 }, order: 30, risk: 'high', help: null, level: 'advanced', sentence: null, effect: null, words: null });

const DAY = 'tenant.week_starts_on';
const day = { ...item(null), key: DAY, type: 'text', label: 'First day of the week', confirm: false, value: 'monday', default: 'monday', options: ['monday', 'friday', 'sunday'], levels: { platform: null, pack: null, targeted: [], tenant: 'monday' }, order: 1 };
type World = {
  list: string[] | null; version: number; draft: Record<string, unknown> | null; canEdit: boolean;
  /** milliseconds each answer takes */
  slow: { save?: number; explain?: number; draft?: number };
  refuse: { status: number; json: unknown } | null;
  saves: { version: number; values: unknown; confirmed: unknown }[]; drafts: unknown[]; stale: number;
};

/** A server that holds versions as the real one does: a save or a draft on another version than its own is refused. */
async function serve(page: Page, list: string[] | null, over: Partial<World> = {}) {
  const w: World = { list, version: 3, draft: null, canEdit: true, slow: {}, refuse: null, saves: [], drafts: [], stale: 0, ...over };
  const wait = (ms?: number) => new Promise((r) => setTimeout(r, ms ?? 0));
  const stale = () => (w.stale++, { status: 409, json: { code: 'record.stale', params: { current: w.version, entity: 'settings', expected: 3 }, status: 409 } });
  await page.route('**/v1/settings/explain*', async (r) => {
    const json = { version: w.version, items: [{ ...item(w.list), can_edit: w.canEdit }, day] };
    await wait(w.slow.explain);
    await r.fulfill({ json });
  });
  await page.route('**/v1/settings/draft*', async (r) => {
    const how = r.request().method();
    if (how === 'GET') return r.fulfill({ json: { draft: w.draft && { base_version: w.version, changes: w.draft }, version: w.version } });
    const body = r.request().postDataJSON();
    w.drafts.push(body?.changes ?? null);
    await wait(w.slow.draft);
    if (how === 'PUT' && body.base_version !== w.version) return r.fulfill(stale());
    w.draft = body?.changes ?? null;
    return how === 'PUT' ? r.fulfill({ json: {} }) : r.fulfill({ status: 204 });
  });
  await page.route(/\/v1\/settings(\?.*)?$/, async (r) => {
    const body = r.request().postDataJSON();
    w.saves.push(body);
    await wait(w.slow.save);
    if (w.refuse) return r.fulfill(w.refuse);
    if (body.version !== w.version) return r.fulfill(stale());
    w.list = body.values[KEY];
    w.version++;
    return r.fulfill({ json: { version: w.version, items: [] } });
  });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  return w;
}
const card = (page: Page) => page.locator(`[data-key="${KEY}"]`);
const box = (page: Page, name: string) => card(page).getByRole('checkbox', { name, exact: true });
const yes = (page: Page, name: string) => card(page).getByRole('checkbox', { name: `Yes, I want \u201c${name}\u201d in \u201cSensitive fields sent\u201d.` });
const save = (page: Page) => card(page).getByRole('button', { name: 'Save now' });

test('each new entry is confirmed by its name before it can be saved, and only the new ones are', async ({ page }) => {
  const world = await serve(page, ['gender']);
  await expect(box(page, 'gender')).toBeChecked();
  await expect(save(page)).toHaveCount(0);
  await box(page, 'birth_date').check();
  await box(page, 'support_kind').check();
  await expect(save(page), 'NO QUESTION ASKED').toBeDisabled();
  await expect(yes(page, 'gender')).toHaveCount(0);
  await yes(page, 'birth_date').check();
  await expect(save(page), 'ONE YES FOR TWO').toBeDisabled();
  await yes(page, 'support_kind').check();
  await save(page).click();
  await expect.poll(() => world.saves, 'THE NAMES SAID YES TO').toEqual([
    { version: 3, values: { [KEY]: ['birth_date', 'gender', 'support_kind'] }, confirmed: { [KEY]: ['birth_date', 'support_kind'] } },
  ]);
  await expect(card(page).getByRole('status'), 'THE PAGE STILL SHOWS WHAT WAS').toHaveText('Saved. It is live.');
  await expect(box(page, 'birth_date')).toBeChecked();
  await expect(save(page)).toHaveCount(0);
  expect(world.drafts, 'THE DRAFT TOOK IT').toEqual([]);
  // the next save stands on the version the first one made
  await box(page, 'gender').uncheck();
  await save(page).click();
  await expect.poll(() => world.saves[1]).toEqual({ version: 4, values: { [KEY]: ['birth_date', 'support_kind'] }, confirmed: { [KEY]: [] } });
});

test('taking one off asks nothing; an entry unticked and ticked again is confirmed again', async ({ page }) => {
  const world = await serve(page, ['gender']);
  await box(page, 'birth_date').check();
  await yes(page, 'birth_date').check();
  await box(page, 'birth_date').uncheck();
  await expect(save(page)).toHaveCount(0);
  await box(page, 'birth_date').check();
  await expect(yes(page, 'birth_date'), 'AN OLD YES STOOD').not.toBeChecked();
  await expect(save(page)).toBeDisabled();
  await card(page).getByRole('button', { name: 'Cancel' }).click();
  await expect(box(page, 'birth_date')).not.toBeChecked();
  await box(page, 'gender').uncheck();
  await expect(card(page).getByText('Taken off the list: gender.')).toBeVisible();
  await expect(save(page)).toBeEnabled();
  expect(world.saves).toEqual([]);
});

test('someone else changed the list meanwhile: refused in words, and what was ticked beside the old list is gone', async ({ page }) => {
  const world = await serve(page, null);
  await box(page, 'birth_date').check();
  await yes(page, 'birth_date').check();
  Object.assign(world, { list: ['gender'], version: 4 });
  await save(page).click();
  await expect(card(page).getByRole('alert')).toContainText('Someone published other changes meanwhile');
  await expect(box(page, 'birth_date'), 'AN OLD CHOICE STAYED').not.toBeChecked();
  await expect(box(page, 'gender')).toBeChecked();
  await box(page, 'birth_date').check();
  await expect(yes(page, 'birth_date'), 'AN OLD YES CAME BACK').not.toBeChecked();
  // on the version now read, it goes through, and the refusal is no longer said
  await yes(page, 'birth_date').check();
  await save(page).click();
  await expect(card(page).getByRole('status')).toHaveText('Saved. It is live.');
  await expect(card(page).getByRole('alert')).toHaveCount(0);
  expect(world.list).toEqual(['birth_date', 'gender']);
});

test('while a save runs and until its list is read back, nothing here can be ticked or sent twice', async ({ page }) => {
  const world = await serve(page, ['gender'], { slow: { save: 500 } });
  await box(page, 'birth_date').check();
  await yes(page, 'birth_date').check();
  world.slow.explain = 700;
  await save(page).click();
  await expect(save(page), 'IT CAN BE SENT TWICE').toBeDisabled({ timeout: 300 });
  await expect(box(page, 'support_kind'), 'TICKED WHILE IT RUNS').toBeDisabled({ timeout: 100 });
  await expect(yes(page, 'birth_date')).toBeDisabled({ timeout: 100 });
  // saved (the version moved), not read back yet
  await expect.poll(() => world.version).toBe(4);
  await page.waitForTimeout(250);
  expect(await card(page).getByRole('status').count(), 'SAVED OVER THE OLD LIST').toBe(0);
  expect(await box(page, 'support_kind').isDisabled(), 'TICKED BESIDE THE OLD LIST').toBe(true);
  expect(await box(page, 'birth_date').isChecked()).toBe(true);
  await expect(card(page).getByRole('status')).toHaveText('Saved. It is live.');
  await expect(box(page, 'support_kind')).toBeEnabled();
  expect(world.saves).toHaveLength(1);
});

test('a change to another setting made during the save is kept, on the version the save made', async ({ page }) => {
  const world = await serve(page, null, { slow: { save: 500 } });
  await box(page, 'gender').check();
  await yes(page, 'gender').check();
  await save(page).click();
  await page.locator(`[data-key="${DAY}"] select`).selectOption('friday');
  await expect(card(page).getByRole('status')).toHaveText('Saved. It is live.');
  await expect.poll(() => world.draft, 'THE OTHER CHANGE IS LOST').toEqual({ [DAY]: 'friday' });
  await expect(page.locator(`[data-key="${DAY}"] select`)).toHaveValue('friday');
  expect(world.stale).toBe(0);
});

test('a draft save still running is answered before the confirmed one goes out', async ({ page }) => {
  const world = await serve(page, null, { slow: { draft: 500 } });
  await page.locator(`[data-key="${DAY}"] select`).selectOption('friday');
  await box(page, 'gender').check();
  await yes(page, 'gender').check();
  await save(page).click();
  await expect(card(page).getByRole('status')).toHaveText('Saved. It is live.');
  await expect.poll(() => world.draft, 'IT OVERTOOK THE DRAFT').toEqual({ [DAY]: 'friday' });
  expect(world.stale).toBe(0);
});

test('a change made while a refused save is being answered stays on the page', async ({ page }) => {
  const world = await serve(page, null, { slow: { save: 500 }, refuse: { status: 403, json: { code: 'access.denied', params: {}, status: 403 } } });
  await box(page, 'gender').check();
  await yes(page, 'gender').check();
  await save(page).click();
  await page.locator(`[data-key="${DAY}"] select`).selectOption('friday');
  await expect.poll(() => world.draft).toEqual({ [DAY]: 'friday' });
  await page.waitForTimeout(100);
  await expect(card(page).getByRole('alert'), 'THE NEXT SAVE HID THE REFUSAL').toBeVisible();
  await expect(page.locator(`[data-key="${DAY}"] select`), 'THE PAGE LOST THE OTHER CHANGE').toHaveValue('friday');
});

test('a refusal is said once, wherever the card is by then, and what was ticked is still there', async ({ page }) => {
  await serve(page, null, { slow: { save: 400 }, refuse: { status: 403, json: { code: 'access.denied', params: {}, status: 403 } } });
  await box(page, 'gender').check();
  await yes(page, 'gender').check();
  await save(page).click();
  await page.getByRole('searchbox').fill('week');
  const said = page.getByText("Changes can't be saved here");
  await expect(said, 'REFUSED IN SILENCE').toHaveCount(1);
  await page.getByRole('searchbox').fill('');
  await expect(card(page).getByRole('alert')).toBeVisible();
  await expect(said, 'SAID TWICE').toHaveCount(1);
  await expect(box(page, 'gender'), 'THE TICKS ARE GONE').toBeChecked();
  await expect(yes(page, 'gender')).toBeChecked();
  await card(page).getByRole('button', { name: 'Cancel' }).click();
  await expect(said, 'IT NEVER ENDS').toHaveCount(0);
});

test('a change to the same list waiting in the draft goes with the save: published later, it would undo it', async ({ page }) => {
  const world = await serve(page, ['birth_date', 'gender'], { draft: { [KEY]: ['gender'], [DAY]: 'friday' } });
  await box(page, 'support_kind').check();
  await yes(page, 'support_kind').check();
  await save(page).click();
  await expect(card(page).getByRole('status')).toHaveText('Saved. It is live.');
  await expect.poll(() => world.draft, 'THE DRAFT WOULD UNDO IT').toEqual({ [DAY]: 'friday' });
  await expect(card(page).getByText('Not live yet')).toHaveCount(0);
  expect(world.list).toEqual(['birth_date', 'gender', 'support_kind']);
});

test('who may not change it sees the list and no way to; the way back to the standard value is the list itself', async ({ page }) => {
  await serve(page, ['gender'], { canEdit: false });
  await expect(box(page, 'gender')).toBeChecked();
  await expect(box(page, 'gender'), 'A READER CAN TICK').toBeDisabled();
  await page.unrouteAll();
  await serve(page, ['gender']);
  await page.reload();
  await expect(box(page, 'gender')).toBeEnabled();
  await expect(card(page).getByRole('button', { name: 'Back to' }), 'THE DRAFT CAN EMPTY IT').toHaveCount(0);
});

test('a value the pack no longer offers is still shown, so it can be taken off', async ({ page }) => {
  const world = await serve(page, ['old_field']);
  await box(page, 'old_field').uncheck();
  await save(page).click();
  await expect.poll(() => world.saves).toEqual([{ version: 3, values: { [KEY]: [] }, confirmed: { [KEY]: [] } }]);
});
