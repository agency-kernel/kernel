// `picker.distinct_in_repeat` (ADR 035), web and native: one form per row, each choosing from the same list; a choice
// held by another row, saved or only typed, is not offered, and is again once that row gives it back.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const SITES = ['North', 'South', 'East'].map((name) => ({ id: name.toLowerCase(), name, display_name: name, can: {} }));

type Opts = { distinct?: boolean; auto?: boolean; page?: string; hide?: 'rule' | 'show_if' };
async function open(page: Page, base: string, { distinct = true, auto = false, page: size, hide }: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const picker = { query: 'q.org_units.list', ...(distinct ? { distinct_in_repeat: true } : {}) };
  const props = { entity: 'learner', item_title: 'last_name', mode: 'edit', command: 'learner.update', args: { id: 'item.id' }, record: { query: 'q.learner.one', args: { id: 'item.id' } }, layout: [{ fields: [{ field: 'site_id', picker, ...(hide === 'show_if' ? { show_if: "form.notes != 'hide'" } : {}) }, 'notes'] }] };
  files.pages['page.each'] = {
    format: 'ui/1', id: 'page.each', route: '/each', title: { t: 'title.learners' }, params: { only: { type: 'string' } }, data: { all: { query: 'q.learners.list' } },
    layout: { type: 'stack', id: 'root', children: [{ type: 'repeat', id: 'each', source: 'all', template: { type: 'block', id: 'one', block: 'form@2', props } }] },
  };
  if (size) files.tenant.queries['q.org_units.list'].args.limit = size;
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries }));
  // Ash holds a saved choice, the others none
  const rows: any[] = ['Ash', 'Birch', 'Cedar'].map((last_name, i) => ({ id: `s${i}`, first_name: 'Sam', last_name, notes: null, site_id: i ? null : 'north', version: 1, _can: { edit: true, 'learner.update': true } }));
  const asked: any[] = [];
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      const source = { where: {}, live: [], depends: [], code: null, search: null, auto_select: auto, fill: [], locked: [] };
      if (entity === 'learner') m.fields = m.fields.map((f: any) => (f.name === 'site_id' ? { ...f, ...(auto ? { source: { ...source, depends: [{ on: 'notes', match: 'name', when_empty: 'any' }] } } : { source: null }) } : f));
      if (entity === 'learner' && hide === 'rule') m.fields = m.fields.map((f: any) => (f.name === 'site_id' ? { ...f, form: { visible: "record.notes != 'hide'", when_hidden: 'clear' } } : f));
      return json(route, 200, m);
    }
    if (kind !== 'records') return json(route, 200, { items: [] });
    if (req.method() !== 'GET') return json(route, 200, { record: { ...rows.find((r) => r.id === id), ...req.postDataJSON() } });
    if (entity === 'org_unit') {
      const filter = u.searchParams.get('filter');
      asked.push(filter);
      // as the kernel: a record's own id is filtered by the ids to read only (crates/server/tests/id_filter.rs)
      const terms: any[] = filter ? (JSON.parse(filter).and ?? [JSON.parse(filter)]) : [];
      if (terms.some((t) => t.field === 'id' && t.op !== 'in')) return json(route, 422, { code: 'filter.bad_operator', params: {} });
      const items = SITES.slice(0, Number(u.searchParams.get('limit') ?? 20));
      return json(route, 200, { items: auto ? items.slice(0, 1) : items, total: items.length, can: {} });
    }
    if (id) return json(route, 200, rows.find((r) => r.id === id) ?? {});
    return json(route, 200, { items: rows, total: rows.length, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.each`);
  return { asked, rows };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  const form = (page: Page, who: string) => page.getByRole('form', { name: who });
  const box = (page: Page, who: string) => form(page, who).getByRole('combobox').first();
  const options = (page: Page, who: string) => form(page, who).getByRole('listbox').getByRole('option');
  const pick = async (page: Page, who: string, site: string) => {
    await box(page, who).click();
    const o = options(page, who).filter({ hasText: site });
    await (name === 'web' ? o.getByRole('button') : o).click();
  };

  test(`${name}: a choice of another row is not offered, and is again once given back`, async ({ page }) => {
    await open(page, base);
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch'), `DISTINCT SAVED ${name}: what another row has saved was offered`).toHaveText(['South', 'East']);
    await pick(page, 'Birch', 'South');
    await box(page, 'Cedar').click();
    await expect(options(page, 'Cedar'), `DISTINCT TYPED ${name}: what another row holds unsaved was offered`).toHaveText(['East']);
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch'), `DISTINCT OWN ${name}: a row lost its own choice`).toHaveText(['South', 'East']);
    await pick(page, 'Birch', 'East');
    await expect(options(page, 'Cedar'), `DISTINCT BACK ${name}: an open list kept the old answer`).toHaveText(['South']);
  });

  test(`${name}: a short page of taken ones still offers the next`, async ({ page }) => {
    await open(page, base, { page: '1' });
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch'), `DISTINCT ROOM ${name}: the page held only what is taken`).toHaveText(['South']);
  });

  test(`${name}: a hidden choice is given back by a rule, and kept by an edit's show_if`, async ({ page }) => {
    for (const [hide, left] of [['rule', ['North', 'South', 'East']], ['show_if', ['South', 'East']]] as const) {
      await open(page, base, { hide });
      await page.reload();
      await expect(form(page, 'Ash').getByRole('combobox')).toHaveCount(1);
      await form(page, 'Ash').getByLabel('Notes').first().fill('hide');
      await expect(form(page, 'Ash').getByRole('combobox')).toHaveCount(0);
      await box(page, 'Birch').click();
      await expect(options(page, 'Birch'), `DISTINCT HIDDEN ${hide} ${name}`).toHaveText([...left]);
    }
  });

  test(`${name}: a row that is no longer on the page holds nothing`, async ({ page }) => {
    const { rows } = await open(page, base);
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch'), `DISTINCT LATE ${name}: the server lists it, the picker must not`).toHaveText(['South', 'East']);
    rows.shift();
    await page.evaluate(() => (location.hash = '#/page.each?only=x'));
    await expect(form(page, 'Ash')).toHaveCount(0);
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch'), `DISTINCT LEFT ${name}: a row of the visit before still holds its choice`).toHaveText(['North', 'South', 'East']);
  });

  test(`${name}: without the setting every row is offered the whole list`, async ({ page }) => {
    const { asked } = await open(page, base, { distinct: false });
    await box(page, 'Birch').click();
    await expect(options(page, 'Birch')).toHaveText(['North', 'South', 'East']);
    expect(asked.at(-1)).toBe(null);
  });

  test(`${name}: the only option left is not chosen by itself, as it is without the setting`, async ({ page }) => {
    // the site depends on the notes and only one ever fits
    for (const distinct of [false, true]) {
      const { asked } = await open(page, base, { distinct, auto: true });
      if (distinct) await page.reload();
      await form(page, 'Birch').getByLabel('Notes').first().fill('x');
      if (!distinct) await expect(box(page, 'Birch')).not.toHaveValue('');
      else {
        await page.waitForTimeout(600); // what must not happen has had its time
        await expect(box(page, 'Birch'), `DISTINCT AUTO ${name}: two rows would be given the same choice at once`).toHaveValue('');
        expect(asked).toEqual([]);
      }
    }
  });
}
