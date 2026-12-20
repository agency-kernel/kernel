// page-header@1 (Phase 1) on web and native: the title as a heading, the subtitle, the icon (web draws registry
// icons; an unknown name draws nothing) and the header's actions. The block is added to a compiled page document, first
// in its root, so it opens the page (G-PCC-PW9): it is the page's one level-1 heading and the shell bar draws no title.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
function withHeader(page: any, icon: string) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen')
      doc.root.children.unshift({
        type: 'block',
        id: 'hdr',
        block: 'page-header@1',
        props: { title: 'Billing overview', subtitle: 'Invoices this month', icon },
        actions: [{ kind: 'route', route: 'page.invoices', label: 'Open invoices' }],
      });
    await route.fulfill({ response: res, json: doc });
  });
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`${kind}: the page header shows its title, subtitle, icon and actions`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withHeader(page, 'receipt');
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByRole('heading', { level: 1, name: 'Billing overview' })).toBeVisible();
    // G-PCC-PW9: the title shows once; the header is the page's only level-1 heading, the shell bar has none
    if (kind === 'web') await expect(page.locator('header.top h1'), 'PW9 web: THE SHELL BAR DRAWS NO TITLE').toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1 }), `PW9 ${kind}: ONE LEVEL-1 HEADING, THE PAGE HEADER`).toHaveCount(1);
    await expect(page.getByText('Invoices this month')).toBeVisible();
    await expect(page.getByText('Open invoices').first()).toBeVisible();
    if (kind === 'web') await expect(page.locator('.page-header svg[data-icon="receipt"]')).toHaveCount(1);
  });

  test(`${kind}: a page header with an unknown icon draws no icon and no error`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withHeader(page, 'no-such-icon');
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByRole('heading', { level: 1, name: 'Billing overview' })).toBeVisible();
    await expect(page.locator('[data-node="hdr"] svg, [data-testid="node-hdr"] svg')).toHaveCount(0);
  });
}
