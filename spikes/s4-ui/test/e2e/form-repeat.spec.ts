// One form per related record (ADR 033 decision 23), web and native: each is saved by its own write, a refused one
// stays open with its reason, the others keep what was typed, and each says whether it is saved.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

type Opts = { onPage?: (n: number) => Promise<void>; onWrite?: (n: number, rows: any[]) => Promise<void> | void; onStart?: (rows: any[]) => void; max?: number; net?: { dead: boolean }; layout?: (each: any) => any };
async function open(page: Page, base: string, form: object, { onPage, onWrite, onStart, max, net, layout = (each) => ({ type: 'stack', id: 'root', children: [each] }) }: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.each'] = {
    format: 'ui/1', id: 'page.each', route: '/each', title: { t: 'title.learners' }, data: { all: { query: 'q.learners.list' } },
    layout: layout({ type: 'repeat', id: 'each', source: 'all', ...(max ? { max } : {}), template: { type: 'block', id: 'one', block: 'form@2', props: { entity: 'learner', item_title: 'last_name', ...form } } }),
  };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries }));
  const flags = { edit: true, 'learner.update': true };
  const rows: any[] = ['Ash', 'Birch', 'Cedar'].map((last_name, i) => ({ id: `s${i}`, first_name: 'Sam', last_name, notes: null, version: 1, _can: flags }));
  onStart?.(rows);
  const writes: { id: string; body: any }[] = [];
  let lists = 0;
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (net && kind === 'me' && entity === 'offline') return json(route, 200, { forms: ['learner'], keep_days: 3, queue_max: 20, replay_window_minutes: 1440 });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind !== 'records') return json(route, 200, { items: [] });
    if (req.method() === 'GET') {
      const row = rows.find((r) => r.id === id);
      if (id) return row ? json(route, 200, row) : json(route, 404, { code: 'record.not_found', params: {} });
      lists++;
      await onPage?.(lists);
      return json(route, 200, { items: rows, total: rows.length, can: { create: true } });
    }
    const body = req.postDataJSON();
    if (u.searchParams.get('dry_run') === 'true') return json(route, 200, { record: { ...body, id: id ?? 'new' } });
    if (net?.dead) return route.abort('failed');
    writes.push({ id, body });
    await onWrite?.(writes.length, rows);
    if (body.notes === 'no') return json(route, 422, { code: 'field.too_long', params: { field: 'notes' }, errors: [{ code: 'field.too_long', params: { field: 'notes' } }] });
    const row = rows.find((r) => r.id === id);
    if (row) Object.assign(row, body, { version: row.version + 1, last_name: row.last_name === 'Ash' ? 'Ash-2' : row.last_name });
    rows.reverse(); // the list is ordered otherwise after a write
    return json(route, 200, row ?? { ...body, id: 'new', version: 1 });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.each`);
  return { writes, lists: () => lists };
}

const EDIT = { mode: 'edit', command: 'learner.update', args: { id: 'item.id' }, record: { query: 'q.learner.one', args: { id: 'item.id' } }, layout: [{ fields: ['notes'] }] };
const CREATE = { mode: 'create', command: 'learner.create', values: { last_name: 'item.last_name', site_id: 'item.id', level: '"y7"', mode: '"remote"' }, layout: [{ fields: ['first_name'] }] };
const names = (page: Page) => page.getByRole('form').evaluateAll((fs) => fs.map((f) => f.getAttribute('aria-label')));

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  const one = (page: Page, who: string) => page.getByRole('form', { name: who });
  test(`${name}: each form is saved by its own write and the others keep what was typed`, async ({ page }) => {
    let release = () => {};
    const slow = new Promise<void>((r) => (release = r));
    const { writes } = await open(page, base, EDIT, { onPage: (n) => (n > 1 ? slow : Promise.resolve()) });
    const notes = (who: string) => one(page, who).getByLabel('Notes').first();
    await notes('Ash').fill('first');
    await notes('Birch').fill('no');
    await notes('Cedar').fill('third');
    await expect(one(page, 'Ash').getByRole('status')).toHaveText('Not saved');
    await one(page, 'Ash').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Ash').getByRole('status'), `FORM REPEAT ${name}: a saved form does not say so`).toHaveText('Saved');
    // the page is still reading its list again
    await expect(notes('Cedar'), `FORM REPEAT ${name}: saving one form threw away what was typed in another`).toHaveValue('third');
    release();
    await expect(one(page, 'Ash-2'), 'the page has read its list again').toBeVisible();
    expect(await names(page), `FORM REPEAT ${name}: the forms changed places while they were typed in`).toEqual(['Ash-2', 'Birch', 'Cedar']);
    await expect(notes('Cedar'), `FORM REPEAT ${name}: what was typed moved to another record`).toHaveValue('third');
    await expect(one(page, 'Ash-2').getByRole('status'), `FORM REPEAT KEPT ${name}: a form started afresh when its row was read again`).toHaveText('Saved');
    await one(page, 'Birch').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Birch').getByRole('alert').first()).toBeVisible();
    await expect(one(page, 'Birch').getByRole('status')).toHaveText('Not saved');
    await expect(notes('Birch')).toHaveValue('no');
    await one(page, 'Cedar').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Cedar').getByRole('status')).toHaveText('Saved');
    expect(writes.map((w) => [w.id, w.body.notes])).toEqual([['s0', 'first'], ['s1', 'no'], ['s2', 'third']]);
    // an edit is no create: it may be changed and saved again
    await notes('Cedar').fill('fourth');
    await expect(one(page, 'Cedar').getByRole('status')).toHaveText('Not saved');
    await one(page, 'Cedar').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Cedar').getByRole('status')).toHaveText('Saved');
    expect(writes.at(-1)!.body.notes, `FORM REPEAT ${name}: an edit could be saved once only`).toBe('fourth');
    const ids = await page.getByRole('form').locator('[id]').evaluateAll((els) => els.map((e) => e.id));
    expect(ids.length, `FORM REPEAT ${name}: labels of one form point at another`).toBe(new Set(ids).size);
  });

  test(`${name}: a record made from a row is made once, however often Save is pressed`, async ({ page }) => {
    let answer = () => {};
    const slow = new Promise<void>((r) => (answer = r));
    const { writes } = await open(page, base, CREATE, { onWrite: (n) => (n === 1 ? slow : undefined) });
    const first = (who: string) => one(page, who).getByLabel(/^First name/).first();
    const save = (who: string) => one(page, who).getByRole('button', { name: 'Save' });
    await first('Ash').fill('Ada');
    await save('Ash').click();
    await expect.poll(() => writes.length).toBe(1);
    // the answer is still on its way: a second press sends nothing and nothing more can be typed
    await expect(first('Ash'), `FORM REPEAT TYPED ${name}: the field took more after Save`).toBeDisabled();
    if (name === 'web') await one(page, 'Ash').evaluate((f) => (f as HTMLFormElement).requestSubmit()); // as Enter does, past the button
    await save('Ash').click({ force: true });
    await first('Ash').pressSequentially('x', { timeout: 500 }).catch(() => {});
    await expect(first('Ash'), `FORM REPEAT ${name}: what was typed after Save would be in no record`).toHaveValue('Ada');
    answer();
    await expect(one(page, 'Ash').getByRole('status')).toHaveText('Saved');
    await expect(save('Ash'), `FORM REPEAT ONCE ${name}: offered again once the record is made`).toBeDisabled();
    if (name === 'web') await one(page, 'Ash').evaluate((f) => (f as HTMLFormElement).requestSubmit()); // as Enter does, past the button
    await save('Ash').click({ force: true });
    await first('Birch').fill('Bo');
    await save('Birch').click();
    await expect(one(page, 'Birch').getByRole('status')).toHaveText('Saved');
    expect(writes.map((w) => [w.body.first_name, w.body.last_name]), `FORM REPEAT ${name}: a second press made a second record`).toEqual([['Ada', 'Ash'], ['Bo', 'Birch']]);
  });

  test(`${name}: a create that was refused can be put right`, async ({ page }) => {
    const { writes } = await open(page, base, { ...CREATE, layout: [{ fields: ['first_name', 'notes'] }] });
    await one(page, 'Ash').getByLabel(/^First name/).first().fill('Ada');
    await one(page, 'Ash').getByLabel('Notes').first().fill('no');
    await one(page, 'Ash').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Ash').getByRole('status')).toHaveText('Not saved');
    await expect(one(page, 'Ash').getByRole('alert').first()).toBeVisible();
    await one(page, 'Ash').getByLabel('Notes').first().fill('yes');
    await one(page, 'Ash').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Ash').getByRole('status')).toHaveText('Saved');
    expect(writes.map((w) => w.body.notes)).toEqual(['no', 'yes']);
  });

  test(`${name}: a create kept on the phone is made once, and says it is saved only then`, async ({ page }) => {
    const net = { dead: true };
    const { writes } = await open(page, base, { ...CREATE, layout: [{ fields: ['first_name', 'notes'] }] }, { net });
    const first = (who: string) => one(page, who).getByLabel(/^First name/).first();
    const kept = (who: string) => one(page, who).getByRole('status').filter({ hasText: /kept on this phone/i });
    for (const [who, typed, notes] of [['Ash', 'Ada', 'yes'], ['Birch', 'Bo', 'no']]) {
      await first(who).fill(typed);
      await one(page, who).getByLabel('Notes').first().fill(notes);
      await one(page, who).getByRole('button', { name: 'Save' }).click();
      await expect(kept(who)).toBeVisible();
      await expect(one(page, who).getByText(/^(Not )?saved$/i), `FORM REPEAT KEPT SAID ${name}: a save the server has not seen reads as saved`).toHaveCount(0);
      await expect(first(who), `FORM REPEAT KEPT OPEN ${name}: what is typed after a kept create would be in no record`).toBeDisabled();
    }
    net.dead = false;
    await expect(one(page, 'Ash').getByText('Saved', { exact: true }), 'sent by itself once the connection works').toBeVisible({ timeout: 20000 });
    await expect(first('Ash'), `FORM REPEAT KEPT MADE ${name}: a record made from a kept save could be made again`).toBeDisabled();
    // the server refuses the other: it says why and can be put right
    await expect(first('Birch'), `FORM REPEAT KEPT REFUSED ${name}: a refused create stayed locked`).toBeEnabled({ timeout: 20000 });
    await page.waitForTimeout(800); // a preview on opening again would have answered by now, and taken the reason away
    await expect(one(page, 'Birch').getByRole('alert').first(), `FORM REPEAT REASON ${name}: the form opened again without saying why`).toBeVisible();
    await expect(one(page, 'Birch').getByRole('status')).toHaveText('Not saved');
    await one(page, 'Birch').getByLabel('Notes').first().fill('fine');
    await one(page, 'Birch').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Birch').getByRole('status')).toHaveText('Saved');
    expect(writes.map((w) => [w.body.first_name, w.body.notes])).toEqual([['Ada', 'yes'], ['Bo', 'no'], ['Bo', 'fine']]);
  });

  test(`${name}: a list that changes after a save takes no form away, in a grid too`, async ({ page }) => {
    // two forms at most; the save takes its own row off the list, out of the reader's sight, and orders the others otherwise
    const { lists } = await open(page, base, EDIT, { max: 2, layout: (each) => ({ type: 'grid', id: 'root', children: [each] }), onWrite: (_, rows) => void rows.splice(1, 1) });
    await one(page, 'Ash').getByLabel('Notes').first().fill('about Ash');
    await one(page, 'Birch').getByLabel('Notes').first().fill('done');
    await one(page, 'Birch').getByRole('button', { name: 'Save' }).click();
    await expect.poll(lists).toBeGreaterThan(1);
    await page.waitForTimeout(300); // the new list is drawn: what must not happen has had its time
    await expect(one(page, 'Ash').getByLabel('Notes').first(), `FORM REPEAT GRID ${name}: what was typed went with the list`).toHaveValue('about Ash');
    await expect(one(page, 'Birch').getByRole('status'), `FORM REPEAT GONE ${name}: the form saved went with its record`).toHaveText('Saved');
    expect(await names(page)).toEqual(['Ash', 'Birch']);
  });

  test(`${name}: what was typed is never saved on another record`, async ({ page }) => {
    // the row names the record it is about in `first_name`; saving Birch gives Ash's row to another
    const about = { ...EDIT, args: { id: 'item.first_name' }, record: { query: 'q.learner.one', args: { id: 'item.first_name' } } };
    const { writes } = await open(page, base, about, { onStart: (rows) => rows.forEach((r) => (r.first_name = r.id)), onWrite: (_, rows) => void (rows[0].first_name = 's2') });
    await one(page, 'Ash').getByLabel('Notes').first().fill('about s0');
    await one(page, 'Birch').getByLabel('Notes').first().fill('fine');
    await one(page, 'Birch').getByRole('button', { name: 'Save' }).click();
    await expect(one(page, 'Ash').getByLabel('Notes').first(), `FORM REPEAT ${name}: text typed for one record stands on another`).toHaveValue('');
    expect(writes.map((w) => w.id)).toEqual(['s1']);
  });

  test(`${name}: a create form outside a repeat is as it was`, async ({ page }) => {
    const { writes } = await open(page, base, { ...CREATE, item_title: undefined, title: { t: 'title.new' }, values: { ...CREATE.values, last_name: '"Example"', site_id: '"s0"' } }, { layout: (each) => ({ type: 'stack', id: 'root', children: [each.template] }) });
    const form = page.getByRole('form').first();
    for (const who of ['Ada', 'Bo']) {
      await form.getByLabel(/^First name/).first().fill(who);
      await form.getByRole('button', { name: 'Save' }).click();
      await expect.poll(() => writes.at(-1)?.body.first_name, `FORM REPEAT OUTSIDE ${name}: a form of its own was locked after one save`).toBe(who);
    }
    await expect(form.getByRole('status')).toHaveCount(0);
  });
}
