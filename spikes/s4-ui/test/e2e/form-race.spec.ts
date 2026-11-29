// A form keeps every edit the user made, whatever order the record and the server's answers come back in. Reported
// on a loaded host: two quick edits in a drawer, then Save, and the saved record missed one of them. An edit made as
// the record lands must survive it, and the record must survive the edit: the save carries both edits, the record's
// stored values and its version. The records API is mocked (page.route): the record is held until the test lets it
// land, the first dry-run preview answers 1.5 s late, and the CPU is throttled 20x, the order a busy host produces.
// On the old form this is red on every run, one way or the other: the edit lost, or the record's values and version.
import { test, expect, type Page, type Route } from '@playwright/test';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { DEV, WEB } from './util';

const PACKS = new URL('../../../../packs/', import.meta.url).pathname;

// Entity metadata as the records edge serves it, built from the pack's blueprints and English labels, so the
// mock follows the pack instead of a copy of it.
const i18n: Record<string, string> = {};
const blueprints: Record<string, any> = {};
for (const p of readdirSync(PACKS)) {
  const t = join(PACKS, p, 'i18n', 'en.yaml');
  if (existsSync(t)) Object.assign(i18n, parse(readFileSync(t, 'utf8')));
  const d = join(PACKS, p, 'blueprints');
  if (existsSync(d)) for (const f of readdirSync(d)) {
    const b = parse(readFileSync(join(d, f), 'utf8'), { merge: true });
    blueprints[b.entity] = b;
  }
}
const label = (k: string) => i18n[k] ?? k;
function meta(entity: string) {
  const b = blueprints[entity];
  const option = (f: string, v: string) => (i18n[`option.${entity}.${f}.${v}`] ? label(`option.${entity}.${f}.${v}`) : v);
  return {
    entity, label: label(b.label), display: b.display ?? null, status_field: b.lifecycle?.field ?? null,
    fields: (b.fields ?? []).map((f: any) => ({
      name: f.name, type: String(f.type), nullable: !!f.nullable, required: !f.nullable && !f.default, label: label(f.label),
      rules: f.rules ?? {}, ref: f.ref ?? null, label_column: null,
      options: (f.rules?.options ?? []).map((v: string) => ({ value: v, label: option(f.name, v) })),
    })),
    states: (b.lifecycle?.states ?? []).map((s: any) => ({ value: s.id, label: label(s.label) })),
    commands: Object.fromEntries(Object.entries(b.commands ?? {}).map(([n, c]: [string, any]) => [n, { label: label(c.label), from: c.from ?? [], fields: c.fields ?? [], inputs: [] }])),
    list: { search: b.list?.search ?? [], filter: b.list?.filter ?? [], sort: b.list?.sort ?? [], default_sort: b.list?.default_sort ?? null },
  };
}

const SECTION = { id: 's1', occurrence_id: 'o1', site_id: 'site-a', author_id: 'u1', role: 'provider', status: 'draft', summary: null, progress: null, homework: 'Page 12', next_steps: null, due_at: '2026-11-29T18:00:00Z', submitted_at: null, validated_at: null, returned_reason: null, returned_at: null, version: 3, _can: { edit: true, hand_in: true } };
const SECTION_2 = { ...SECTION, id: 's2', summary: 'Fractions review', homework: null, version: 7 };
const SCORE = { id: 'sc1', section_id: 's1', score: null, attitude: null, comment: 'Reads well', version: 3, _can: { edit: true } };

/**
 * Mock the records API; returns the bodies of the real (non-dry-run) writes. `holdWrites`: previews and saves wait
 * until `releaseWrites()`, and `inflight` counts the ones waiting.
 */
async function mockApi(page: Page, opts: { holdWrites?: boolean } = {}) {
  const saved: Record<string, any>[] = [];
  const previewed: Record<string, any>[] = [];
  let release!: () => void;
  const landed = new Promise<void>((ok) => (release = ok));
  let releaseWrites!: () => void;
  const writesGate = new Promise<void>((ok) => (releaseWrites = ok));
  const inflight = { previews: 0, saves: 0 };
  let previews = 0;
  const json = (route: Route, body: unknown) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    const rows: Record<string, any[]> = { report_section: [SECTION, SECTION_2], report_score: [SCORE] };
    if (route.request().method() !== 'GET') {
      const body = JSON.parse(route.request().postData() || '{}');
      const rec = (rows[entity] ?? []).find((r) => r.id === id) ?? {};
      const dry = !!u.searchParams.get('dry_run');
      if (opts.holdWrites) {
        inflight[dry ? 'previews' : 'saves']++;
        await writesGate;
      }
      if (dry) {
        previewed.push({ ...body, _id: id });
        if (previews++ === 0 && !opts.holdWrites) await new Promise((r) => setTimeout(r, 1500)); // the first preview answers late
        return json(route, { record: { ...rec, ...body, version: 4 } });
      }
      saved.push({ ...body, _id: id });
      return json(route, { ...rec, ...body, version: 4 });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, meta(entity)) : route.fulfill({ status: 404, body: '{}' });
    if (kind === 'views') return json(route, { items: [] });
    if (kind === 'history') return json(route, { items: [], truncated: false });
    if (kind === 'records' && id === 'count') return json(route, { total: 0, by: {} });
    if (kind === 'records' && id) {
      if (rows[entity]?.some((x) => x.id === id)) await landed; // the form's record lands when the test says
      const r = (rows[entity] ?? []).find((x) => x.id === id);
      return r ? json(route, r) : route.fulfill({ status: 404, contentType: 'application/json', body: '{"code":"record.not_found"}' });
    }
    const items = (rows[entity] ?? []).filter((r) => [...u.searchParams].every(([k, v]) => !k.startsWith('f.') || String(r[k.slice(2)]) === v));
    return json(route, { items, total: items.length, can: { create: false } });
  });
  return { saved, previewed, release, releaseWrites, inflight };
}

/**
 * Make the first edit the moment the form's record lands: when Save turns enabled (the record and its flags are
 * rendered) and before React's effects for that render run, as a key press does on a loaded host.
 */
async function editAsRecordLands(page: Page, form: string, sel: string, v: string) {
  await page.evaluate(({ form, sel, v }) => {
    const save = document.querySelector(`form[data-node=${form}] button[type=submit]`) as HTMLButtonElement;
    const obs = new MutationObserver(() => {
      if (save.disabled) return;
      obs.disconnect();
      const el = document.querySelector(sel) as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value')!.set!.call(el, v);
      el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? 'change' : 'input', { bubbles: true }));
    });
    obs.observe(save, { attributes: true });
  }, { form, sel, v });
}

async function throttle(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setCPUThrottlingRate', { rate: 20 });
}

const open = (page: Page, args: string, base = WEB) =>
  page.goto(`${base}/?tenant=oakridge-tutoring&roles=tutor&client=web-1&locale=en&token=t#/page.report?id=s1${args}`);

test.describe('a form keeps every edit when the first preview answers late', () => {
  test.describe.configure({ retries: 0 });

  test('write dialog: summary typed as the record lands, progress picked, saved at once', async ({ page }) => {
    const { saved, release } = await mockApi(page);
    await open(page, '&write=s1');
    const form = page.getByRole('dialog', { name: 'Write the report' });
    await form.getByLabel('Summary').waitFor();
    await throttle(page);
    await editAsRecordLands(page, 'write_form', '#write_form-summary', 'Reading aloud');
    release();
    await form.getByLabel('Progress').selectOption({ label: 'On track' });
    await form.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => saved.length, { timeout: 30_000 }).toBe(1);
    // both edits, and the record they were made on: its stored values and the version the write is checked against
    expect(saved[0]).toMatchObject({ summary: 'Reading aloud', progress: 'on_track', homework: 'Page 12', version: 3 });
  });

  test('score dialog: score picked as the record lands, then attitude, saved once the preview is ok', async ({ page }) => {
    const { saved, release } = await mockApi(page);
    await open(page, '&score=sc1');
    const form = page.getByRole('dialog', { name: 'Score a pupil' });
    await form.getByLabel('Score', { exact: true }).waitFor();
    await throttle(page);
    await editAsRecordLands(page, 'score_form', '#score_form-score', 'secure');
    release();
    await form.getByLabel('Attitude', { exact: true }).selectOption({ label: 'Engaged' });
    await expect(page.locator('form[data-node=score_form]')).toHaveAttribute('data-preview', 'ok', { timeout: 30_000 });
    await form.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => saved.length, { timeout: 30_000 }).toBe(1);
    expect(saved[0]).toMatchObject({ score: 'secure', attitude: 'engaged', comment: 'Reads well', version: 3 });
  });
});

test('a form switched to another record without closing starts from that record', async ({ page }) => {
  const { saved, release } = await mockApi(page);
  release();
  await open(page, '&write=s1');
  const form = page.getByRole('dialog', { name: 'Write the report' });
  await expect(form.getByLabel('Homework')).toHaveValue('Page 12');
  await form.getByLabel('Summary').fill('Reading aloud');
  await form.getByLabel('Progress').selectOption({ label: 'On track' });
  // the same drawer, now on the second record (a link, back/forward, or an edited address)
  await page.evaluate(() => (location.hash = '#/page.report?id=s1&write=s2'));
  await expect(form.getByLabel('Summary')).toHaveValue('Fractions review');
  await expect(form.getByLabel('Progress')).toHaveValue('');
  await form.getByLabel('Next steps').fill('Word problems');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saved.length, { timeout: 30_000 }).toBe(1);
  expect(saved[0]).toEqual({ _id: 's2', summary: 'Fractions review', progress: null, homework: null, next_steps: 'Word problems', version: 7 });
});

test('a save and a preview of one record still on their way when the drawer moves to another', async ({ page }) => {
  const { saved, release, releaseWrites, inflight } = await mockApi(page, { holdWrites: true });
  release();
  await open(page, '&write=s1');
  const form = page.getByRole('dialog', { name: 'Write the report' });
  await expect(form.getByLabel('Homework')).toHaveValue('Page 12');
  await form.getByLabel('Summary').fill('Reading aloud');
  await expect.poll(() => inflight.previews).toBe(1);
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => inflight.saves).toBe(1);
  await page.evaluate(() => (location.hash = '#/page.report?id=s1&write=s2'));
  await expect(form.getByLabel('Summary')).toHaveValue('Fractions review');
  await form.getByLabel('Next steps').fill('Word problems');
  // the first record's preview and save answer now, after the move
  releaseWrites();
  await expect.poll(() => saved.length).toBe(1);
  await page.waitForTimeout(500);
  expect(new URL(page.url()).hash).toContain('write=s2'); // the old save does not take the user elsewhere
  await expect(form.getByLabel('Next steps')).toHaveValue('Word problems');
  await expect(form.getByLabel('Summary')).toHaveValue('Fractions review');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saved.length).toBe(2);
  expect(saved[1]).toEqual({ _id: 's2', summary: 'Fractions review', progress: null, homework: null, next_steps: 'Word problems', version: 7 });
});

test('an edit made while the save is on its way stays, and the next save carries the new version', async ({ page }) => {
  const { saved, previewed, release, releaseWrites, inflight } = await mockApi(page, { holdWrites: true });
  release();
  await open(page, '&write=s1');
  const form = page.getByRole('dialog', { name: 'Write the report' });
  await expect(form.getByLabel('Homework')).toHaveValue('Page 12');
  await form.getByLabel('Summary').fill('Reading aloud');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => inflight.saves).toBe(1);
  await form.getByLabel('Next steps').fill('Word problems');
  releaseWrites();
  await expect.poll(() => saved.length).toBe(1);
  expect(saved[0]).toMatchObject({ _id: 's1', summary: 'Reading aloud', version: 3 });
  await page.waitForTimeout(500);
  // the save answered, but not about what the form now holds: it stays open with the later edit, previewed again
  // with the new version (an answer about the old version, a conflict, would otherwise stay shown)
  await expect(form.getByLabel('Next steps')).toHaveValue('Word problems');
  await expect.poll(() => previewed.some((b) => b.version === 4 && b.next_steps === 'Word problems')).toBe(true);
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saved.length).toBe(2);
  expect(saved[1]).toMatchObject({ _id: 's1', summary: 'Reading aloud', next_steps: 'Word problems', version: 4 });
});

test('under StrictMode (development React) the form previews and saves', async ({ page }) => {
  const { saved, release } = await mockApi(page);
  release();
  await open(page, '&write=s1', DEV);
  const form = page.getByRole('dialog', { name: 'Write the report' });
  await expect(form.getByLabel('Homework')).toHaveValue('Page 12', { timeout: 30_000 });
  await form.getByLabel('Summary').fill('Reading aloud');
  await expect(page.locator('form[data-node=write_form]')).toHaveAttribute('data-preview', 'ok', { timeout: 10_000 });
  await form.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => saved.length).toBe(1);
  await expect(page).toHaveURL(/#\/page\.report\?id=s1$/); // the save answered and the drawer closed
});
