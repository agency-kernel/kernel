// Tiles (Phase 1) on web and native: icon, tone accent and caption; an unknown tone or icon draws nothing and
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
    if (kind === 'native') await expect(page.getByRole('region').filter({ hasText: 'This month' }).last().locator('svg'), 'THE PHONE DRAWS THE ICON').toHaveCount(1);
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

// G20: a tile's hint is a tooltip on hover and on keyboard focus, and the tile's accessible description (not a
// `title`): a tile without a link takes focus itself; a tile with a link describes the link.
test('web: a tile\'s hint shows on hover and on focus and is its accessible description', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withTile(page, { hint: 'Invoices sent and not yet paid' });
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const tile = page.locator('.tile').first();
  const tip = tile.getByRole('tooltip');
  await expect(tip).toBeHidden();
  await expect(tile.locator('[title]')).toHaveCount(0);
  // hover
  await tile.hover();
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText('Invoices sent and not yet paid');
  await page.mouse.move(1390, 890);
  await expect(tip).toBeHidden();
  // keyboard focus: the focusable element (the tile, or its link) carries the description
  const target = (await tile.locator('a').count()) > 0 ? tile.locator('a').first() : tile;
  await expect(target).toHaveAccessibleDescription('Invoices sent and not yet paid');
  await target.focus();
  await expect(tip).toBeVisible();
  await target.blur();
  await expect(tip).toBeHidden();
});

// WCAG 2.2 SC 1.4.13: the pointer can move from the tile onto its tooltip without losing it (no gap), and Escape hides
// it without moving focus, until the pointer leaves the tile or focus leaves it.
test('web: a tile\'s hint is hoverable, and Escape dismisses it on hover and on focus', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withTile(page, { hint: 'Invoices sent and not yet paid' });
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const tile = page.locator('.tile').first();
  const tip = tile.getByRole('tooltip');
  await tile.hover();
  await expect(tip).toBeVisible();
  const t = (await tile.boundingBox())!;
  const h = (await tip.boundingBox())!;
  expect(h.y - (t.y + t.height), 'no gap between the tile and its tooltip').toBeLessThanOrEqual(0);
  // walk the pointer down from inside the tile onto the tooltip, one pixel at a time: it never vanishes
  const x = h.x + Math.min(10, h.width / 2);
  for (let y = t.y + t.height - 3; y <= h.y + h.height / 2; y += 1) {
    await page.mouse.move(x, y);
    await expect(tip, `visible at y=${y}`).toBeVisible();
  }
  // Escape on hover hides it; leaving and coming back shows it again
  await page.keyboard.press('Escape');
  await expect(tip).toBeHidden();
  await page.mouse.move(1390, 890);
  await tile.hover();
  await expect(tip).toBeVisible();
  await page.mouse.move(1390, 890);
  // Escape on focus hides it and keeps focus; focus leaving and returning shows it again
  const target = (await tile.locator('a').count()) > 0 ? tile.locator('a').first() : tile;
  await target.focus();
  await expect(tip).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(tip).toBeHidden();
  await expect(target).toBeFocused();
  await target.blur();
  await target.focus();
  await expect(tip).toBeVisible();
});

test('web: a tile without a hint has no tooltip and takes no extra focus stop', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const tile = page.locator('.tile').first();
  await expect(tile.getByRole('tooltip')).toHaveCount(0);
  await expect(tile).not.toHaveAttribute('tabindex', /.*/);
  await expect(tile).not.toHaveAttribute('aria-describedby', /.*/);
});
