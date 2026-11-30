// Tiles (Phase 1) on web and native: icon (web), tone accent and caption; an unknown tone or icon draws nothing and
// the tile still shows its value. The props are set on a compiled page document.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
function withTile(page: any, extra: Record<string, unknown>) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    const find = (n: any): any => (n?.id === 'fin_tile' ? n : [...(n?.children ?? []), ...(n?.template ? [n.template] : [])].map(find).find(Boolean));
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) Object.assign(t.props, extra);
    await route.fulfill({ response: res, json: doc });
  });
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`${kind}: a tile shows its caption, icon and tone`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withTile(page, { icon: 'chart', tone: 'brand', caption: 'This month' });
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByText('This month').first()).toBeVisible();
    if (kind === 'web') {
      const tile = page.locator('.tile').first();
      await expect(tile).toHaveAttribute('data-tone', 'brand');
      await expect(tile.locator('svg[data-icon="chart"]')).toHaveCount(1);
      expect(await tile.getAttribute('style')).toContain('var(--color-brand-text)');
    }
  });

  test(`${kind}: an unknown tone or icon on a tile draws nothing and keeps the value`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withTile(page, { icon: 'no-such-icon', tone: 'no-such-tone' });
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    await expect(page.getByText('Invoiced this month').first()).toBeVisible();
    if (kind === 'web') {
      const tile = page.locator('.tile').first();
      await expect(tile).toHaveAttribute('data-tone', 'neutral');
      await expect(tile.locator('svg')).toHaveCount(0);
    }
  });
}
