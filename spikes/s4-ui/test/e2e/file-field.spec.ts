// ADR 031: a file field on the live records detail shows its name and size. Its bytes come down with the caller's
// token and are saved under the file's name. A caller who may edit the record uploads, replaces and removes the
// file; one who may not sees the download only. Native shows the name and size. Web and native, on oakridge's learners page with the records API mocked and a
// file field added to the learner's meta.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const AGREEMENT = { name: 'agreement.pdf', type: 'pdf', size: 2048, sha256: 'ab' };
const FIELD = { name: 'agreement', type: 'file', nullable: true, required: false, label: 'Agreement', rules: {}, options: [], ref: null, label_column: null };

function withFileField(files: any) {
  let found = 0;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (n.block === 'detail@1' && n.props?.query === 'q.learner.one' && n.props.sections?.length) {
      n.props.sections[0].fields = [...n.props.sections[0].fields, 'agreement'];
      found++;
    }
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(files.pages['page.learners']);
  expect(found, 'the learners page has its records detail').toBeGreaterThan(0);
}

type Seen = { method: string; path: string; auth: string | null; body: string | null };

async function open(page: Page, canEdit: boolean, opts: { failGet?: boolean; base?: string } = {}): Promise<Seen[]> {
  const files: any = structuredClone(loadTenant(TENANT));
  withFileField(files);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const seen: Seen[] = [];
  const can = canEdit ? { edit: true } : {};
  const records: Record<string, unknown> = {
    'l-1': { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', status: 'active', agreement: AGREEMENT, _can: can },
    'l-2': { id: 'l-2', first_name: 'Grace', last_name: 'Hopper', status: 'active', agreement: null, _can: can },
    'l-3': { id: 'l-3', first_name: 'Mary', last_name: 'Somerville', status: 'active', agreement: { name: 'third.pdf', type: 'pdf', size: 512, sha256: 'ef' }, _can: can },
  };
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const url = new URL(req.url());
    const [, kind, entity, id] = url.pathname.split('/').filter(Boolean);
    if (kind === 'files') {
      seen.push({ method: req.method(), path: url.pathname + url.search, auth: req.headers()['authorization'] ?? null, body: req.postData() });
      if (req.method() === 'GET' && opts.failGet) return route.abort('failed');
      if (req.method() === 'GET') return route.fulfill({ status: 200, contentType: 'application/pdf', headers: { 'content-disposition': 'attachment' }, body: '%PDF-1.7' });
      if (req.method() === 'PUT') return json(route, 200, { name: 'new.pdf', type: 'pdf', size: 3 * 1024 * 1024, sha256: 'cd' });
      return route.fulfill({ status: 204 });
    }
    if (kind === 'meta' && entity === 'learner') {
      const m = meta(entity);
      return json(route, 200, { ...m, fields: [...m.fields, FIELD] });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: { status: { active: 1 } } });
    if (kind === 'records' && entity === 'learner' && records[id]) return json(route, 200, records[id]);
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${opts.base ?? WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-1`);
  return seen;
}

test('ADR 031 web: a file field downloads with the token, and an editor uploads, replaces and removes it', async ({ page }) => {
  const seen = await open(page, true);
  const field = page.locator('[data-file="agreement"]');
  await expect(field.getByText('agreement.pdf · 2 KB')).toBeVisible();

  const [download] = await Promise.all([page.waitForEvent('download'), field.getByRole('button', { name: 'Download' }).click()]);
  expect(download.suggestedFilename(), 'ADR 031: SAVED UNDER ITS NAME').toBe('agreement.pdf');

  await field.locator('input[type=file]').setInputFiles({ name: 'new.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-new') });
  await expect(field.getByText('new.pdf · 3 MB')).toBeVisible();

  // emptied after the pick: the same file picked again fires a change (setInputFiles would fire one anyway)
  await expect(field.locator('input[type=file]'), 'ADR 031: THE INPUT IS EMPTIED AFTER A PICK').toHaveValue('');
  await field.getByRole('button', { name: 'Remove the file' }).click();
  await expect(field.getByText('Upload a file')).toBeVisible();
  await expect(field.getByRole('button', { name: 'Download' })).toHaveCount(0);
  await expect(field.getByText(/\.pdf/), 'ADR 031: A REMOVED FILE\'S NAME IS GONE').toHaveCount(0);

  // the same file picked again after the removal is sent again
  await field.locator('input[type=file]').setInputFiles({ name: 'new.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-new') });
  await expect(field.getByText('new.pdf · 3 MB'), 'ADR 031: THE SAME FILE AGAIN IS SENT').toBeVisible();

  // The harness signs in with an empty token: the header is sent, as every records call sends it.
  expect(seen, 'ADR 031: EVERY FILE CALL CARRIES THE TOKEN').toEqual([
    { method: 'GET', path: '/v1/files/learner/l-1/agreement', auth: expect.stringMatching(/^Bearer/), body: null },
    { method: 'PUT', path: '/v1/files/learner/l-1/agreement?name=new.pdf', auth: expect.stringMatching(/^Bearer/), body: '%PDF-new' },
    { method: 'DELETE', path: '/v1/files/learner/l-1/agreement', auth: expect.stringMatching(/^Bearer/), body: null },
    { method: 'PUT', path: '/v1/files/learner/l-1/agreement?name=new.pdf', auth: expect.stringMatching(/^Bearer/), body: '%PDF-new' },
  ]);
});

test('ADR 031 web: a reader who may not edit the record downloads only', async ({ page }) => {
  await open(page, false);
  const field = page.locator('[data-file="agreement"]');
  await expect(field.getByRole('button', { name: 'Download' })).toBeVisible();
  await expect(field.getByText('Replace'), 'ADR 031: NO UPLOAD FOR A READER').toHaveCount(0);
  await expect(field.getByRole('button', { name: 'Remove the file' })).toHaveCount(0);
});

test('ADR 031 web: another record shows its own file, never the one drawn before', async ({ page }) => {
  await open(page, true);
  const field = page.locator('[data-file="agreement"]');
  await expect(field.getByText('agreement.pdf · 2 KB')).toBeVisible();
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-2`);
  await expect(page.getByText('Hopper').first()).toBeVisible();
  await expect(field.getByText('agreement.pdf'), 'ADR 031: A RECORD WITHOUT A FILE SHOWS NONE').toHaveCount(0);
  await expect(field.getByRole('button', { name: 'Download' })).toHaveCount(0);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-3`);
  await expect(field.getByText('third.pdf · 512 B'), 'ADR 031: EACH RECORD ITS OWN FILE').toBeVisible();
});

test('ADR 031 web: upload is reached by keyboard, and a failed download is said', async ({ page }) => {
  await open(page, true, { failGet: true });
  const field = page.locator('[data-file="agreement"]');
  await field.getByRole('button', { name: 'Download' }).focus();
  await page.keyboard.press('Tab');
  await expect(field.locator('input[type=file]'), 'ADR 031: UPLOAD IN THE TAB ORDER').toBeFocused();
  await field.getByRole('button', { name: 'Download' }).click();
  await expect(field.getByRole('alert'), 'ADR 031: A NETWORK FAILURE IS SAID').toHaveText('The file could not be sent or fetched: check the connection and try again');
});

test('ADR 031 native: a file field shows its name and size', async ({ page }) => {
  await open(page, true, { base: NATIVE });
  await expect(page.getByText('agreement.pdf · 2 KB'), 'ADR 031 native: FILE NAME AND SIZE').toBeVisible();
});

test('ADR 031 native: a file field downloads with the token, and an editor uploads, replaces and removes it', async ({ page }) => {
  const seen = await open(page, true, { base: NATIVE });
  const field = page.getByTestId('file-agreement');
  await expect(field.getByText('agreement.pdf · 2 KB')).toBeVisible();

  const saved = page.waitForEvent('download');
  await field.getByRole('button', { name: 'Download' }).click();
  expect((await saved).suggestedFilename(), 'ADR 031 native: SAVED UNDER ITS NAME').toBe('agreement.pdf');

  const chooser = page.waitForEvent('filechooser');
  await field.getByRole('button', { name: 'Replace' }).click();
  await (await chooser).setFiles({ name: 'new.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-new') });
  await expect(field.getByText('new.pdf · 3 MB'), 'ADR 031 native: THE UPLOADED FILE IS SHOWN').toBeVisible();

  await field.getByRole('button', { name: 'Remove the file' }).click();
  await expect(field.getByRole('button', { name: 'Upload a file' }), 'ADR 031 native: REMOVED, AN UPLOAD IS OFFERED').toBeVisible();
  await expect(field.getByText(/\.pdf/), "ADR 031 native: A REMOVED FILE'S NAME IS GONE").toHaveCount(0);

  expect(seen).toEqual([
    { method: 'GET', path: '/v1/files/learner/l-1/agreement', auth: expect.stringMatching(/^Bearer/), body: null },
    { method: 'PUT', path: '/v1/files/learner/l-1/agreement?name=new.pdf', auth: expect.stringMatching(/^Bearer/), body: '%PDF-new' },
    { method: 'DELETE', path: '/v1/files/learner/l-1/agreement', auth: expect.stringMatching(/^Bearer/), body: null },
  ]);
});

test('ADR 031 native: a reader who may not edit the record downloads only, and a failure is said', async ({ page }) => {
  await open(page, false, { base: NATIVE, failGet: true });
  const field = page.getByTestId('file-agreement');
  await expect(field.getByRole('button', { name: 'Download' })).toBeVisible();
  await expect(field.getByRole('button', { name: /Replace|Upload|Remove/ }), 'ADR 031 native: NO UPLOAD WITHOUT THE RIGHT').toHaveCount(0);
  await field.getByRole('button', { name: 'Download' }).click();
  await expect(field.getByRole('alert'), 'ADR 031 native: A NETWORK FAILURE IS SAID').toHaveText('The file could not be sent or fetched: check the connection and try again');
});
