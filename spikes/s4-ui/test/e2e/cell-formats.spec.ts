// G25 on the web: a table column in the `steps` format draws one icon per configured step, met or not, with the
// registry's text as its accessible name; a `pill` column's `tone_map` gives each value its tone, and a value the
// map lacks is neutral. The compiled invoices page is served with its table's columns set here; the mock rows get an
// onboarding value (a map of step -> met, or a list of the steps met).
import { test, expect } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children ?? [])].map(find).find(Boolean));

test('web: a steps column and a pill column with a tone map', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.route('**/docs/**', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t)
      t.props.columns = [
        'number',
        { field: 'status', format: 'pill', tone_map: { paid: 'success', sent: 'info' } },
        { field: 'onboarding', label: 'Onboarding', format: 'steps', steps: [{ key: 'email', label: 'Email', icon: 'mail' }, { key: 'contract', label: 'Contract', icon: 'file-text' }, { key: 'photo', label: 'Photo' }] },
      ];
    await route.fulfill({ response: res, json: doc });
  });
  await page.route('**/data/brightpath.json', async (route) => {
    const res = await route.fetch();
    const data = await res.json();
    const steps: Record<string, unknown> = { b1: { email: true, contract: false }, b2: ['email', 'contract', 'photo'], b3: {}, b4: 'unknown' };
    for (const r of data.rows['q.invoices.list']) r.onboarding = steps[r.id];
    await route.fulfill({ response: res, json: data });
  });
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const table = page.locator('[data-node="invoice_table"]');
  const row = (n: string) => table.getByRole('row').filter({ hasText: n });

  // steps: one icon per configured step, in order, met or not; the accessible name is the registry's text
  const b1 = row('BP-1042').locator('.steps');
  await expect(b1).toHaveAttribute('role', 'img');
  await expect(b1).toHaveAccessibleName('1/3 · Email ✓ · Contract ○ · Photo ○');
  await expect(b1.locator('.step')).toHaveCount(3);
  expect(await b1.locator('.step').evaluateAll((s) => s.map((x) => x.getAttribute('data-met')))).toEqual(['true', 'false', 'false']);
  await expect(b1.locator('.step').first().locator('svg[data-icon="mail"]')).toHaveCount(1);
  await expect(row('BP-1043').locator('.steps')).toHaveAccessibleName('3/3 · Email ✓ · Contract ✓ · Photo ✓');
  await expect(row('BP-1044').locator('.steps')).toHaveAccessibleName('0/3 · Email ○ · Contract ○ · Photo ○');
  // a value that is not steps shows as its text, never an error
  await expect(row('BP-1045').locator('.steps')).toHaveCount(0);
  await expect(row('BP-1045')).toContainText('unknown');

  // pill tone map: paid is success, sent is info, draft (not in the map) is neutral
  await expect(row('BP-1045').locator('.pill')).toHaveAttribute('data-tone', 'success');
  await expect(row('BP-1043').locator('.pill')).toHaveAttribute('data-tone', 'info');
  await expect(row('BP-1042').locator('.pill')).toHaveAttribute('data-tone', 'neutral');
});
