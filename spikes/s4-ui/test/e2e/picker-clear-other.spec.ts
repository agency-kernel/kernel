// G-PCC-PICKER-CLEAR, "Other" (k-picker-clear-other, rev8's FYI on #254): an optional single picker set to "Other"
// holds no id, its words in their own field. It shows the clear button too; clearing empties the picker and the
// words, so the form neither asks for them nor sends them. Web and native, on oakridge's learner forms, a "Club"
// reference with an "Other" source added to the learner meta, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CLUBS = [{ id: 's7', name: 'North campus', display_name: 'North campus', can: {} }];
const STORED = { id: 'p1', version: 2, first_name: 'Ada', last_name: 'Example', club_id: null, club_other: 'A club at sea', _can: { edit: true } };

async function setUp(page: Page, base: string, edit = false) {
  const files: any = structuredClone(loadTenant(TENANT));
  const find = (n: any, id: string): any => (Array.isArray(n) ? n.map((x) => find(x, id)).find(Boolean) : n && typeof n === 'object' ? (n.id === id ? n : Object.values(n).map((x) => find(x, id)).find(Boolean)) : undefined);
  const learners = files.pages['page.learners'];
  for (const id of ['new_form', 'edit_form']) find(learners, id).props.layout[0].fields.push({ field: 'club_id', picker: { query: 'q.org_units.list' } }, 'club_other');
  files.tenant.queries[find(learners, 'edit_form').props.record.query].fields.push('club_id', 'club_other');
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: { dry: boolean; body: any }[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && (id === 'p1' || !id) && req.method() !== 'GET') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      posts.push({ dry, body });
      return json(route, 200, { record: { ...STORED, ...body } });
    }
    if (kind === 'records' && entity === 'learner' && id === 'p1') return json(route, 200, STORED);
    if (kind === 'meta' && entity === 'learner') {
      const m: any = meta(entity);
      const field = (name: string, label: string, more: object) => ({ name, type: 'uuid', nullable: true, required: false, label, rules: {}, ref: null, label_column: null, options: [], ...more });
      m.fields.push(field('club_id', 'Club', { ref: 'org_unit', source: { where: {}, live: [], depends: [], other: 'club_other' } }), field('club_other', 'Which club', { type: 'text' }));
      return json(route, 200, m);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'org_unit' && !id) return json(route, 200, { items: CLUBS, total: 1, can: {} });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?${edit ? 'edit=p1' : 'new=1'}`);
  return { posts };
}

const club = (page: Page) => page.getByRole('combobox', { name: /Club/ }).first();
const words = (page: Page) => page.getByRole('textbox', { name: /Which club/ });
const clear = (page: Page) => page.getByRole('button', { name: /^Clear: Club/ });
const saved = (posts: { dry: boolean; body: any }[]) => posts.filter((p) => !p.dry).at(-1)?.body;

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const width of [375, 1440])
    test(`PICKER CLEAR OTHER ${name} ${width}: "OTHER" HAS A CLEAR BUTTON THAT TAKES ITS WORDS TOO`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const { posts } = await setUp(page, base);
      await page.getByRole('textbox', { name: 'First name' }).first().fill('Gia');
      await page.getByRole('textbox', { name: 'Last name' }).first().fill('Learner');
      await club(page).click();
      await page.getByRole('option', { name: 'Other' }).click();
      await expect(club(page)).toHaveValue('Other');
      await words(page).fill('A club abroad');
      await expect(clear(page), `PICKER CLEAR OTHER ${name}: "OTHER" HAS A CLEAR BUTTON`).toBeVisible();
      // a full target, reached from the keyboard and pressed with it
      const box = (await clear(page).boundingBox())!;
      expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(name === 'web' ? 24 : 44);
      await clear(page).focus();
      await page.keyboard.press('Enter');
      await expect(club(page), `PICKER CLEAR OTHER ${name}: THE CLEARED PICKER IS EMPTY`).toHaveValue('');
      await expect(words(page), `PICKER CLEAR OTHER ${name}: THE WORDS ARE NO LONGER ASKED FOR`).toHaveCount(0);
      await expect(clear(page)).toHaveCount(0);
      await page.getByRole('button', { name: /save|create/i }).last().click();
      await expect.poll(() => saved(posts), { timeout: 5000 }).toBeTruthy();
      expect(saved(posts), `PICKER CLEAR OTHER ${name}: THE SAVE SENDS NO WORDS`).toMatchObject({ club_id: null });
      expect(saved(posts).club_other ?? null, `PICKER CLEAR OTHER ${name}: THE SAVE SENDS NO WORDS`).toBeNull();
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    });

// the edit form: the record holds "Other" (no id, its words stored); clearing sends both empty
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`PICKER CLEAR OTHER ${name}: A STORED "OTHER" IS CLEARED WITH ITS WORDS`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 900 });
    const { posts } = await setUp(page, base, true);
    await expect(club(page)).toHaveValue('Other');
    await expect(words(page)).toHaveValue('A club at sea');
    await clear(page).click();
    await expect(club(page)).toHaveValue('');
    await expect(words(page)).toHaveCount(0);
    await page.getByRole('button', { name: /save/i }).last().click();
    await expect.poll(() => saved(posts), { timeout: 5000 }).toBeTruthy();
    expect(saved(posts), `PICKER CLEAR OTHER ${name}: A STORED "OTHER" IS CLEARED WITH ITS WORDS`).toMatchObject({ club_other: null });
  });
