// G-PCC-PW4 on the web and native: a `date_range` column draws a row's start and end dates as one span. The web draws
// the start, a bar filled up to today with a marker at today, then the end; one end alone is the text only. Native
// draws the text. Today is fixed in the browser; the invoices page's table gets the column, its rows the dates.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children ?? [])].map(find).find(Boolean));
const SPANS: Record<string, [unknown, unknown]> = { b1: ['2026-09-01', '2027-06-30'], b2: [null, null], b3: ['2027-01-04', null], b4: ['2025-09-01', '2026-06-30'] };
const TODAY = new Date('2026-12-19T12:00:00Z');

async function setUp(page: any) {
  await page.clock.setFixedTime(TODAY);
  await page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) t.props.columns = ['number', { field: 'starts_on', label: 'Period', format: 'date_range', range: { to: 'ends_on' } }];
    await route.fulfill({ response: res, json: doc });
  });
  await page.route('**/data/brightpath.json', async (route: any) => {
    const res = await route.fetch();
    const data = await res.json();
    for (const r of data.rows['q.invoices.list']) [r.starts_on, r.ends_on] = SPANS[r.id] ?? [null, null];
    await route.fulfill({ response: res, json: data });
  });
}

test('G-PCC-PW4 web: a date_range column draws start, a bar with today on it, and end', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await setUp(page);
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const cell = (n: string) => page.locator('[data-node="invoice_table"]').getByRole('row').filter({ hasText: n }).getByRole('cell').nth(1);
  const current = cell('BP-1042').locator('.timeline');
  await expect(current, 'G-PCC-PW4 web: SPAN NAMED').toHaveAttribute('aria-label', 'Sep 1, 2026 – Jun 30, 2027');
  await expect(current.locator('.timeline-end'), 'G-PCC-PW4 web: BOTH ENDS DRAWN').toHaveText(['Sep 1, 2026', 'Jun 30, 2027']);
  // 109 of 303 days gone by on 19 Dec at noon
  const done = Number(await current.locator('.timeline-bar').getAttribute('data-elapsed'));
  expect(done, 'G-PCC-PW4 web: TODAY ON THE BAR').toBeCloseTo(109.5 / 303, 2);
  await expect(current.locator('.timeline-today'), 'G-PCC-PW4 web: TODAY MARKED').toHaveCount(1);
  // a past span is full with no marker; one end alone is the text; none is a dash
  await expect(cell('BP-1045').locator('.timeline-bar')).toHaveAttribute('data-elapsed', '1.000');
  await expect(cell('BP-1045').locator('.timeline-today')).toHaveCount(0);
  await expect(cell('BP-1044')).toHaveText('Jan 4, 2027 –');
  await expect(cell('BP-1044').locator('.timeline')).toHaveCount(0);
  await expect(cell('BP-1043')).toHaveText('—');
});

test('G-PCC-PW4 native: a date_range column shows the span as text', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await setUp(page);
  noErrors(await open(page, url(NATIVE, FIN, 'native-1.4'), true));
  const row = (n: string) => page.getByRole('row').filter({ hasText: n }).first();
  await expect(row('BP-1042'), 'G-PCC-PW4 native: SPAN SHOWN').toContainText('Sep 1, 2026 – Jun 30, 2027');
  await expect(row('BP-1044')).toContainText('Jan 4, 2027 –');
});
