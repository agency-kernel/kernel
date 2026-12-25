// G-PCL-14 on the web and native: a table cell's second line (a column's `secondary` field). A row whose second field
// is empty shows the value alone, with no dash under it; a long email address on the second line wraps after its `@`
// or before a dot on a narrow screen, without widening the page. The invoices page's table gets a payer column with
// the payer's email as its second line; one row has no email.
import { test, expect } from '@playwright/test';
import { horizontalOverflow, NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children ?? [])].map(find).find(Boolean));
const EMAIL: Record<string, string | null> = {
  b1: 'ravi.patel.accounts-payable@finance-office.example.test',
  b2: null,
  b3: '',
  b4: 'min.kim@example.test',
};

async function setUp(page: any) {
  await page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) t.props.columns = [{ field: 'payer', secondary: 'email' }, 'number', { field: 'amount', format: 'currency' }];
    await route.fulfill({ response: res, json: doc });
  });
  await page.route('**/data/brightpath.json', async (route: any) => {
    const res = await route.fetch();
    const data = await res.json();
    for (const r of data.rows['q.invoices.list']) r.email = EMAIL[r.id] ?? null;
    await route.fulfill({ response: res, json: data });
  });
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  for (const width of [375, 768, 1440]) {
    test(`G-PCL-14 ${kind} ${width}: an empty second field shows no dash under the value`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await setUp(page);
      noErrors(await open(page, url(base, FIN, client), kind === 'native'));
      const list = kind === 'web' ? page.locator('[data-node="invoice_table"]') : page;
      // a phone draws the rows as cards (title and badge, no second line), a wider screen as table rows
      const cards = width < 700;
      const item = (text: string) => list.getByRole(cards ? 'listitem' : 'row').filter({ hasText: text }).first();
      await expect(item('Min Kim')).toBeVisible();
      if (!cards) await expect(item('Min Kim'), `G-PCL-14 ${kind}: A SECOND LINE WITH TEXT IS SHOWN`).toContainText('min.kim@example.test');
      for (const empty of ['Ana Martins', 'City Academy Trust']) {
        await expect(item(empty)).toBeVisible();
        expect(await item(empty).innerText(), `G-PCL-14 ${kind}: NO DASH FOR AN EMPTY SECOND LINE`).not.toContain('—');
      }
      if (kind === 'web' && !cards) {
        await expect(item('Ana Martins').locator('.cell-secondary'), 'G-PCL-14 web: NO SECOND-LINE ELEMENT').toHaveCount(0);
        await expect(item('Min Kim').locator('.cell-secondary')).toHaveCount(1);
      }
      const o = await horizontalOverflow(page);
      expect(o.scroll, `G-PCL-14 ${kind}: NO PAGE OVERFLOW at ${width}`).toBeLessThanOrEqual(o.client);
    });
  }
}

test('G-PCL-14 web: a long email on the second line wraps at its @ or a dot, inside its cell', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page);
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  // a narrow first column, as a table with many columns gives it: the address cannot fit on one line
  await page.addStyleTag({ content: '[data-node="invoice_table"] .cell-frame { display: block; max-width: 14ch; }' });
  const second = page.locator('[data-node="invoice_table"] .cell-secondary').filter({ hasText: 'ravi.patel' }).first();
  await expect(second).toBeVisible();
  // the text a reader sees and copies is the address itself
  await expect(second, 'G-PCL-14 web: ADDRESS TEXT UNCHANGED').toHaveText(EMAIL.b1!);
  await expect(second.locator('wbr'), 'G-PCL-14 web: BREAK POINTS AT @ AND DOTS').toHaveCount(5);
  const box = await second.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const cell = (el.closest('.cell-frame') ?? el.parentElement!).getBoundingClientRect();
    return { right: r.right, cellRight: cell.right, lines: Math.round(r.height / parseFloat(getComputedStyle(el).lineHeight || '16')) };
  });
  expect(box.right, 'G-PCL-14 web: THE ADDRESS STAYS IN ITS CELL').toBeLessThanOrEqual(box.cellRight + 0.5);
  expect(box.lines, 'G-PCL-14 web: IT WRAPS RATHER THAN OVERFLOWS').toBeGreaterThan(1);
});

// rev5 #197 should-fix 2: the records-API table (native/src/blocks/records/table.tsx), not only the mock table. The
// learners list gets a name column with the email as its second line; one learner has none.
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';

const OAK = 'oakridge-tutoring';
const LEARNERS = [
  { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', email: null, level: 'adult', mode: 'remote', status: 'active', can: {} },
  { id: 'l-2', first_name: 'Alan', last_name: 'Turing', email: 'alan.turing@example.test', level: 'adult', mode: 'remote', status: 'active', can: {} },
];
async function recordsApi(page: any, base: string) {
  const reply = (route: any, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  const files: any = structuredClone(loadTenant(OAK));
  const list = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
  // second, as the first column is the row's link
  list.props.columns = ['status', { field: 'last_name', secondary: 'email' }];
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${OAK}/web-1/**/*.json`, (route: any) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return reply(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${OAK}.json`, (route: any) => reply(route, 200, { tenant: OAK, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries }));
  await page.route('**/v1/**', (route: any) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? reply(route, 200, meta(entity)) : reply(route, 404, {});
    if (kind === 'records' && id === 'count') return reply(route, 200, { total: 2, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return reply(route, 200, { items: LEARNERS, total: 2, can: {} });
    return reply(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${OAK}&roles=manager&client=web-1&locale=en#/page.learners`);
}
for (const width of [768, 1440])
  test(`G-PCL-14 native records ${width}: an empty second field shows no dash under the value`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await recordsApi(page, NATIVE);
    await expect(page.getByText('alan.turing@example.test').first(), 'G-PCL-14 native records: A SECOND LINE WITH TEXT IS SHOWN').toBeVisible();
    const row = page.getByRole('row').filter({ hasText: 'Lovelace' }).first();
    await expect(row).toBeVisible();
    expect(await row.innerText(), 'G-PCL-14 native records: NO DASH FOR AN EMPTY SECOND LINE').not.toContain('—');
  });
