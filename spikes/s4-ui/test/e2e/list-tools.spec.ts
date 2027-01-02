// ds-lists on the web: what Modern adds to a list, and that nothing of the list is lost: every column (15 of them) and
// every row action (5) stays within reach.
import { test, expect, type Page } from '@playwright/test';
import { open } from './gallery-page';
import { WEB } from './util';

const list = (page: Page) => page.locator('[data-node="list"]');

const listOf = (files: any) => {
  const find = (n: any): any => (n?.id === 'list' ? n : (n?.children ?? []).map(find).find(Boolean));
  return find(files.pages['page.controls'].layout).props;
};
/** The gallery's list with as many columns as a list may have, five row actions, and columns that gave way before. */
const wide = (files: any) => {
  const p = listOf(files);
  const more = ['id', 'group_id', 'email', 'birth_date', 'notes', 'status', 'mode', 'level', 'first_name', 'created_at', 'display_name', 'group_label', 'version', 'updated_at'];
  p.columns = [{ field: 'last_name', sort: true }, ...more.map((field, i) => ({ field, label: `C${i + 1}`, priority: 5 }))];
  p.row_actions = ['One', 'Two', 'Three', 'Four', 'Five'].map((label, i) => ({ command: i % 2 ? 'learner.reactivate' : 'learner.archive', args: { id: 'row.id' }, label, icon: i === 4 ? 'trash' : undefined, confirm: { text: { t: 'confirm.archive' }, t: 'confirm.archive', danger: true } })).map(({ confirm, ...a }) => ({ ...a, confirm: { t: confirm.t, danger: true } }));
  p.page_size = 25;
  p.pager = 'numbered';
};

test('fifteen columns: all there at any width, the name and the header stay in sight', async ({ page }) => {
  await open(page, WEB, { look: 'modern', width: 1000, change: wide });
  expect(await list(page).locator('thead th:not(.col-actions, .col-select)').count(), 'ALL COLUMNS STAY').toBe(15);
  await expect(list(page).locator('[data-hidden-columns]')).toHaveCount(0);
  const frame = list(page).locator('.tbl-wrap');
  const name = list(page).locator('tbody .col-name').last();
  const head = list(page).locator('thead .col-name');
  await frame.scrollIntoViewIfNeeded();
  const place = async (l: typeof head) => { const [a, f] = [(await l.boundingBox())!, (await frame.boundingBox())!]; return [Math.round(a.x - f.x), Math.round(a.y - f.y)]; };
  const at = await place(head);
  await frame.evaluate((e) => e.scrollTo(e.scrollWidth, e.scrollHeight));
  expect(await frame.evaluate((e) => e.scrollLeft > 100 && e.scrollTop > 100), 'it scrolls both ways').toBe(true);
  expect((await place(head))[1], 'THE HEADER STAYS IN SIGHT').toBe(at[1]);
  expect(Math.abs((await place(name))[0]), 'THE NAME STAYS IN SIGHT').toBeLessThanOrEqual(2);
  const over = (l: typeof head) => l.evaluate((e) => { const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); });
  expect(await over(head), 'THE NAME\'S HEADER IS OVER THE OTHER HEADERS').toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
});

test('five row actions stand in one menu, inside the window on every row', async ({ page }) => {
  await open(page, WEB, { look: 'modern', change: wide });
  const buttons = list(page).locator('.row-more > button');
  await expect(list(page).locator('tbody .row-actions .btn:visible'), 'one button per row').toHaveCount(await buttons.count());
  for (const b of [buttons.first(), buttons.last()]) {
    await b.click();
    const menu = page.getByRole('menu');
    expect((await menu.locator('button').allTextContents()).map((t) => t.trim()), 'EVERY ROW ACTION IS IN THE MENU').toEqual(['One', 'Two', 'Three', 'Four', 'Five']);
    await expect(menu, 'THE MENU IS INSIDE THE WINDOW').toBeInViewport({ ratio: 1 });
    const hit = await menu.locator('button').last().evaluate((e) => { const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); });
    expect(hit, 'nothing covers it').toBe(true);
    await page.keyboard.press('Escape');
    await expect(b).toBeFocused();
  }
  await buttons.first().click();
  await buttons.first().locator('svg').click();
  await expect(page.getByRole('menu'), 'THE BUTTON CLOSES ITS MENU').toHaveCount(0);
  await buttons.first().click();
  await list(page).locator('h2').click();
  await expect(page.getByRole('menu'), 'a click beside it closes it').toHaveCount(0);
  await expect(buttons.first()).toHaveAccessibleName(/: \S/);
  await buttons.first().click();
  await page.getByRole('menu').getByRole('button', { name: 'One' }).click();
  await expect(page.getByRole('alertdialog'), 'an action still asks first').toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await buttons.first().click();
  const gap = async () => Math.round((await page.getByRole('menu').boundingBox())!.y - (await buttons.first().boundingBox())!.y);
  const was = await gap();
  await list(page).locator('.tbl-wrap').evaluate((e) => e.scrollBy(0, 12));
  await expect.poll(gap, { message: 'THE MENU GOES WITH ITS ROW' }).toBe(was);
});

for (const [width, height] of [[1400, 600], [1000, 700], [1400, 420]])
  test(`eight row actions on a low window, ${width} by ${height}: every one in reach`, async ({ page }) => {
    const names = ['One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight'];
    await open(page, WEB, {
      look: 'modern',
      change: (files) => {
        wide(files);
        const p = listOf(files);
        p.row_actions = names.map((label) => ({ ...p.row_actions[0], label }));
      },
    });
    await page.setViewportSize({ width, height });
    const button = list(page).locator('.row-more > button').first();
    // the button a little above the middle, then a little below it: the menu opens under it, then over it
    for (const off of [-20, 20]) {
      await button.evaluate((e, off) => { const b = e.getBoundingClientRect(); window.scrollBy(0, b.top + b.height / 2 - innerHeight / 2 - off); }, off);
      await button.click();
      const items = page.getByRole('menu').locator('button');
      expect((await items.allTextContents()).map((t) => t.trim())).toEqual(names);
      const [menu, own] = [(await page.getByRole('menu').boundingBox())!, (await button.boundingBox())!];
      expect(menu.y > own.y, 'the side with more room').toBe(off < 0);
      for (const [i, name] of names.entries()) {
        await items.nth(i).evaluate((e) => e.scrollIntoView({ block: 'nearest' }));
        const hit = await items.nth(i).evaluate((e) => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight && e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); });
        expect(hit, `EVERY ACTION IS IN REACH ON A LOW WINDOW: ${name}, ${off < 0 ? 'under' : 'over'} the button`).toBe(true);
      }
      await page.keyboard.press('Escape');
    }
  });

test('a printed list has every row and column', async ({ page }) => {
  await open(page, WEB, { look: 'modern', change: wide });
  const frame = list(page).locator('.tbl-wrap');
  const cut = () => frame.evaluate((e) => getComputedStyle(e).overflow !== 'visible' && e.scrollHeight > e.clientHeight + 1);
  expect(await cut(), 'on the screen it scrolls').toBe(true);
  await page.emulateMedia({ media: 'print' });
  expect(await cut(), 'A PRINTED LIST HAS EVERY ROW').toBe(false);
});
