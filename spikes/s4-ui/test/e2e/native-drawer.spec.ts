// The native renderer's drawer regions (registry.tsx Drawer): nothing while the route argument `open_on` is unset;
// set, a modal dialog named by the region, with a link to its `close` route and the region's blocks, framed as the
// web renderer's drawer (what the blocks inside render is their own renderers' parity, test/unit/native-*.test.ts). The tutoring tenant's report page: write and score forms are drawers on `write` and `score`.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, url, WEB } from './util.ts';

const screen = (args: string) => ({ tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.report', args });

async function at(page: Page, base: string, args: string, native: boolean) {
  await page.goto(url(base, screen(args), 'native-1.4'));
  await page.locator(native ? '[data-testid="state-ready"]' : '.app[data-state="ready"]').waitFor({ timeout: 15_000 });
}

test('a drawer is closed until its route argument is set', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await at(page, NATIVE, 'id=s1', true);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByRole('form', { name: 'Write the report' })).toHaveCount(0);
});

test('set, it is a modal dialog with a close link to its route, as on the web', async ({ browser }) => {
  const trees: string[] = [];
  for (const [base, native] of [[WEB, false], [NATIVE, true]] as const) {
    const page = await browser.newPage({ viewport: { width: 360, height: 800 } });
    await at(page, base, 'id=s1&write=s1', native);
    const dialog = page.getByRole('dialog', { name: 'Write the report' });
    await expect(dialog).toBeVisible();
    await expect(page.getByRole('dialog')).toHaveCount(1);
    await expect(dialog.getByRole('link', { name: 'Close' })).toHaveAttribute('href', '#/page.report?id=s1');
    // the frame: the dialog's own lines down to the region's first block (the form, by its name)
    const lines = (await dialog.ariaSnapshot()).split('\n');
    trees.push(lines.slice(0, lines.findIndex((l) => l.includes('form "Write the report"')) + 1).join('\n'));
    await page.close();
  }
  expect(trees[1]).toEqual(trees[0]);
});
