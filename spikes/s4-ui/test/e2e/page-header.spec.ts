// page-header@1 (Phase 1) on web and native: the title as a heading, the subtitle, the icon (an unknown name draws nothing) and the header's actions. The block is added to a compiled page document, first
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
    await expect(page.locator(kind === 'web' ? '.page-header svg[data-icon="receipt"]' : '[data-testid="node-hdr"] svg'), 'THE PHONE DRAWS THE ICON').toHaveCount(1);
  });

  test(`${kind}: a page header with an unknown icon draws no icon and no error`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withHeader(page, 'no-such-icon');
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByRole('heading', { level: 1, name: 'Billing overview' })).toBeVisible();
    await expect(page.locator('[data-node="hdr"] svg, [data-testid="node-hdr"] svg')).toHaveCount(0);
  });
}

// G-PCL-25: an action outside a table (here the page header's) holds its `show_if` whatever its kind: a route or a
// link whose condition is false is not drawn; one whose condition holds is.
function withShowIf(page: any) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen')
      doc.root.children.unshift({
        type: 'block',
        id: 'hdr',
        block: 'page-header@1',
        props: { title: 'Billing overview' },
        actions: [
          { kind: 'route', route: 'page.invoices', label: 'Hidden route', show_if: 'false' },
          { kind: 'route', route: 'page.invoices', label: 'Shown route', show_if: 'true' },
          { kind: 'link', href: 'https://example.test/help', label: 'Hidden link', show_if: '1 == 2' },
          { kind: 'link', href: 'https://example.test/help', label: 'Shown link', show_if: '1 == 1' },
        ],
      });
    await route.fulfill({ response: res, json: doc });
  });
}
const cases = [
  ['web', WEB, 'web-1', 375],
  ['web', WEB, 'web-1', 768],
  ['web', WEB, 'web-1', 1440],
  ['native', NATIVE, 'native-1.4', 390],
] as const;
for (const [kind, base, client, width] of cases)
  test(`${kind} ${width}: G-PCL-25 A ROUTE OR LINK ACTION HOLDS ITS SHOW_IF OUTSIDE A TABLE`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await withShowIf(page);
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByRole('heading', { level: 1, name: 'Billing overview' })).toBeVisible();
    await expect(page.getByText('Shown route').first()).toBeVisible();
    await expect(page.getByText('Shown link').first()).toBeVisible();
    await expect(page.getByText('Hidden route'), `G-PCL-25 ${kind}: A ROUTE WHOSE SHOW_IF FAILS IS NOT DRAWN`).toHaveCount(0);
    await expect(page.getByText('Hidden link'), `G-PCL-25 ${kind}: A LINK WHOSE SHOW_IF FAILS IS NOT DRAWN`).toHaveCount(0);
    // the shown route is a link the keyboard reaches
    if (kind === 'web') {
      const shown = page.getByRole('link', { name: 'Shown route' });
      await shown.focus();
      await expect(shown).toBeFocused();
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    }
  });
