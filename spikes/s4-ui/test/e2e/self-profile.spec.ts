// G89 "my profile" in the browser, web and native: the person's own entry is read with `self=true`; an edit form of the
// fields the person may change themself (individual's `access.self_update`: first name, last name, phone) is enabled
// on the row's `_can.self_update` although `_can.edit` is false, and its write is a plain update of those fields only.
// A form that also lays out a field the person may not change stays disabled for them. The records API is mocked; it
// answers as the kernel's self edit does (kernel contract "Who must follow: the UI").
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { slotForm } from '../minutes-fixture';

const TENANT = 'oakridge-tutoring';
const QUERY = 'q.individual.mine';
const COMMAND = 'individual.update';
const ME = { id: 'p1', first_name: 'Tia', last_name: 'Ess', phone: '0600000000', email: 'tia@example.test', time_zone: null as string | null, version: 4, _can: { edit: false, self_update: true } };
type Me = Omit<typeof ME, '_can'> & { city?: string; postal_code?: string; _can: { edit: boolean; self_update: boolean; self_answers?: boolean } };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** The first name input, by its label (the page holds other text boxes). */
const first = (page: Page) => page.getByRole('textbox', { name: 'First name', exact: true });

async function setUp(page: Page, base: string, fields: string[], me: Me = ME, role = 'coordinator', stays = false, required: string[] = []) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[QUERY] = { entity: 'individual', kind: 'one', fields: ['id', 'first_name', 'last_name', 'phone', 'email', 'time_zone', 'city', 'postal_code', 'birth_date'], params: { id: 'string' }, args: { self: 'true' } };
  files.tenant.commands = [...new Set([...(files.tenant.commands ?? []), COMMAND])];
  const r = (files.cedar.roles[role] = structuredClone(files.cedar.roles.coordinator));
  r.queries = [...new Set([...r.queries, QUERY])];
  r.commands = [...new Set([...r.commands, COMMAND])];
  const form = slotForm(files);
  form.props = { ...form.props, entity: 'individual', command: COMMAND, record: { query: QUERY, args: { id: 'params.edit' } }, layout: [{ fields }] };
  delete form.props.values;
  if (stays) delete form.props.on_success;
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const writes: any[] = [];
  const reads: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...meta(entity), fields: meta(entity).fields.map((f: any) => (required.includes(f.name) ? { ...f, required: true } : f)) }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'individual' && id === 'p1' && route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      if (body.version !== me.version) return json(route, 409, { code: 'record.stale', params: {} });
      // the kernel's rule: only the self_update fields without `edit`
      const theirs = ['first_name', 'last_name', 'phone', 'time_zone', 'version', ...(me._can.self_answers ? ['city'] : [])];
      if (!Object.keys(body).some((k) => k !== 'version')) return json(route, 403, { code: 'access.forbidden', params: {} }); // an empty write needs `edit`
      const other = Object.keys(body).find((k) => !me._can.edit && !theirs.includes(k));
      if (other) return json(route, 403, { code: 'access.forbidden', params: { field: other } });
      if (u.searchParams.get('dry_run')) return json(route, 200, { record: { ...me, ...body } });
      writes.push(body);
      me = { ...me, ...body, version: me.version + 1 }; // stored, as the next read shows it
      return json(route, 200, me);
    }
    if (kind === 'records' && entity === 'individual' && id === 'p1') {
      reads.push(u.search);
      return json(route, 200, me);
    }
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/page.learners?edit=p1`);
  /** Someone of the staff changes the record meanwhile. */
  const staff = (change: Partial<Me>) => void (me = { ...me, ...change, version: me.version + 1 });
  return { writes, reads, staff };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G89 ${name}: the person edits their own name and phone on _can.self_update, sending only those fields`, async ({ page }) => {
    const { writes, reads } = await setUp(page, base, ['first_name', 'last_name', 'phone']);
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await expect(first(page), 'the own entry, read').toHaveValue('Tia');
    expect(reads, `G89 ${name}: my profile reads with self=true`).toContain('?self=true');
    await expect(save, `G89 ${name}: SELF FORM ENABLED on _can.self_update`).toBeEnabled();
    await first(page).fill('Tea');
    await save.click();
    await expect.poll(() => writes.length, { message: `G89 ${name}: the self edit writes` }).toBe(1);
    expect(writes[0], `G89 ${name}: only the self fields and the version`).toEqual({ first_name: 'Tea', last_name: 'Ess', phone: '0600000000', version: 4 });
  });

  test(`G89 ${name}: a form with a field the person may not change stays disabled for them`, async ({ page }) => {
    const { writes } = await setUp(page, base, ['first_name', 'email']);
    await expect(first(page)).toHaveValue('Tia');
    await expect(page.getByRole('button', { name: 'Save', exact: true }), `G89 ${name}: needs edit`).toBeDisabled();
    expect(writes).toEqual([]);
  });

  // A person's own answers (k-onboarding-own-answers): theirs until their file is validated, by `_can.self_answers`.
  for (const role of ['tutor', 'parent']) {
    const mine = (self_answers: boolean): Me => ({ ...ME, city: 'Oakridge', postal_code: '1000', _can: { edit: false, self_update: true, self_answers } });
    const city = (page: Page) => page.getByRole('textbox', { name: 'City', exact: true });
    const save = (page: Page) => page.getByRole('button', { name: 'Save', exact: true });

    test(`own answers ${name}: a ${role} saves theirs before their file is validated`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'city'], mine(true), role);
      await expect(city(page)).toHaveValue('Oakridge');
      await expect(save(page), `OWN ANSWERS OPEN ${name}: the form saves`).toBeEnabled();
      await city(page).fill('Elmwood');
      await save(page).click();
      await expect.poll(() => writes.length, { message: `${name}: the answer is written` }).toBe(1);
      expect(writes[0], `${name}: with the field that is always theirs`).toEqual({ first_name: 'Tia', city: 'Elmwood', version: 4 });
    });

    // the agency keeps one of the answers for its staff: the row's flag does not say which, the write refuses it
    test(`own answers ${name}: a ${role} saves beside an answer the agency keeps for its staff`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'city', 'postal_code'], mine(true), role);
      await expect(page.getByRole('textbox', { name: 'Postal code', exact: true })).toHaveValue('1000');
      await city(page).fill('Elmwood');
      await save(page).click();
      await expect.poll(() => writes.length, { message: `UNTOUCHED ANSWER STAYS HOME ${name}` }).toBe(1);
      expect(writes[0]).toEqual({ first_name: 'Tia', city: 'Elmwood', version: 4 });
    });

    test(`own answers ${name}: a ${role} puts an answer back after a save`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'city'], mine(true), role, true);
      await expect(city(page)).toHaveValue('Oakridge');
      for (const [i, v] of ['Elmwood', 'Oakridge'].entries()) {
        await expect(save(page)).toBeEnabled();
        await city(page).fill(v);
        await save(page).click();
        await expect.poll(() => writes.length, { message: `${name}: write ${i + 1}` }).toBe(i + 1);
        expect(writes[i].city, `ANSWER PUT BACK ${name}`).toBe(v);
      }
    });

    test(`own answers ${name}: a ${role} keeps their name open, not their answers, once it is`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'city'], mine(false), role);
      await expect(city(page), `${name}: the answer stays readable`).toHaveValue('Oakridge');
      if (name === 'web') await expect(city(page), 'OWN ANSWERS LOCKED web').toBeDisabled();
      else await expect(page.getByTestId('ff-read-only-city'), 'OWN ANSWERS LOCKED native').toBeVisible();
      await first(page).fill('Tea');
      await save(page).click();
      await expect.poll(() => writes.length, { message: `OWN NAME SAVES ${name}` }).toBe(1);
      expect(writes[0], `${name}: the closed answer is not sent`).toEqual({ first_name: 'Tea', version: 4 });
    });
  }

  test(`own answers ${name}: a form of answers alone is shut once the file is validated`, async ({ page }) => {
    await setUp(page, base, ['city'], { ...ME, city: 'Oakridge', _can: { edit: false, self_update: true, self_answers: false } }, 'tutor');
    await expect(page.getByLabel('City', { exact: true })).toHaveValue('Oakridge');
    await expect(page.getByRole('button', { name: 'Save', exact: true }), `ANSWERS ALONE SHUT ${name}`).toBeDisabled();
    if (name === 'web') await expect(page.getByLabel('City', { exact: true })).toBeDisabled();
    else await expect(page.getByTestId('ff-read-only-city')).toBeVisible();
  });

  test(`own answers ${name}: a form of answers saved as it is makes no write and is not refused`, async ({ page }) => {
    const { writes } = await setUp(page, base, ['city'], { ...ME, city: 'Oakridge', _can: { edit: false, self_update: true, self_answers: true } }, 'tutor');
    await expect(page.getByLabel('City', { exact: true })).toHaveValue('Oakridge');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Save', exact: true }), `NOTHING CHANGED ${name}: the form goes on as after a save`).toHaveCount(0);
    expect(writes).toEqual([]);
  });

  // #452: a save that changes nothing kept the version read since, and a later press wrote the old answer over staff's
  test(`own answers ${name}: a form saved as it is never writes over what staff changed meanwhile`, async ({ page }) => {
    const { writes, reads, staff } = await setUp(page, base, ['city'], { ...ME, city: 'Oakridge', _can: { edit: false, self_update: true, self_answers: true } }, 'tutor', true);
    await expect(page.getByLabel('City', { exact: true })).toHaveValue('Oakridge');
    staff({ city: 'Elmwood' });
    for (let i = 0; i < 3; i++) {
      const seen = reads.length;
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => reads.length, { message: `${name}: press ${i + 1} reads the record again` }).toBeGreaterThan(seen);
      await page.waitForTimeout(200); // the read reaches the form
    }
    expect(writes, `STAFF CHANGE KEPT ${name}`).toEqual([]);
    // a real change made on the old record is refused as stale, not written
    await page.getByLabel('City', { exact: true }).fill('Ashford');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('alert').first(), `${name}: STALE`).toBeVisible();
    expect(writes).toEqual([]);
  });

  test(`own answers ${name}: a required answer nobody gave is asked for, without a write`, async ({ page }) => {
    const { writes } = await setUp(page, base, ['birth_date'], { ...ME, _can: { edit: false, self_update: true, self_answers: true } }, 'tutor', false, ['birth_date']);
    const save = page.getByRole('button', { name: 'Save', exact: true });
    await expect(save).toBeEnabled();
    await save.click();
    await expect(page.getByRole('alert').first(), `ASKED FOR ${name}`).toBeVisible();
    await expect(save).toBeVisible();
    expect(writes).toEqual([]);
  });

  // k-reader-time-zone part 2: the person's own time zone, shown as the device's while they have none, saved by them.
  test.describe(`${name}: a reader in New York`, () => {
    test.use({ timezoneId: 'America/New_York' });
    const zone = (page: Page) => page.getByLabel('Time zone', { exact: true });

    test(`${name}: a person with no zone sees the device's and saves it`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'time_zone']);
      await expect(first(page)).toHaveValue('Tia');
      await expect(zone(page), `${name}: DEVICE ZONE PREFILLED`).toHaveValue('America/New_York');
      await page.waitForTimeout(500);
      expect(writes, `${name}: the app never writes the zone by itself`).toEqual([]);
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => writes.length, { message: `${name}: the person's save writes` }).toBe(1);
      expect(writes[0], `${name}: the zone the person saved, with the self fields shown`).toEqual({ first_name: 'Tia', time_zone: 'America/New_York', version: 4 });
    });

    // rev7 kmob #197: staff editing someone else's record never write their own device's zone on that person
    test(`${name}: staff editing another person's record send no zone of their own`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'time_zone'], { ...ME, _can: { edit: true, self_update: false } });
      await expect(first(page)).toHaveValue('Tia');
      await expect(zone(page), `${name}: NO DEVICE ZONE ON ANOTHER PERSON`).toHaveValue('');
      await first(page).fill('Tea');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => writes.length).toBe(1);
      expect(writes[0], `${name}: the record's own zone, none`).toEqual({ first_name: 'Tea', time_zone: null, version: 4 });
    });

    test(`${name}: a person's own zone is kept, never replaced by the device's`, async ({ page }) => {
      const { writes } = await setUp(page, base, ['first_name', 'time_zone'], { ...ME, time_zone: 'Asia/Tokyo' });
      await expect(first(page)).toHaveValue('Tia');
      await expect(zone(page), `${name}: STORED ZONE KEPT`).toHaveValue('Asia/Tokyo');
      await first(page).fill('Tea');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => writes.length).toBe(1);
      expect(writes[0]).toEqual({ first_name: 'Tea', time_zone: 'Asia/Tokyo', version: 4 });
    });
  });
}
