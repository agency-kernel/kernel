// k-person-picture: a record's picture (a file field named by `detail@1`'s `picture`) is drawn before its title, read
// with the caller's token. Without one, or when its read is refused, the title's initials instead. A picture the
// reader uploads in the record's own file field shows in the header at once, and a removed one gives way to the
// initials. Web and native, on oakridge's learners page with the records API mocked and a picture field added.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { readFileSync } from 'node:fs';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
// a 1x1 png
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
const FIELD = { name: 'picture', type: 'file', nullable: true, required: false, label: 'Picture', rules: {}, options: [], ref: null, label_column: null };

function withPicture(files: any) {
  let found = 0;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (n.block === 'detail@1' && n.props?.query === 'q.learner.one' && n.props.sections?.length) {
      n.props.picture = 'picture';
      n.props.sections[0].fields = [...n.props.sections[0].fields, 'picture'];
      found++;
    }
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(files.pages['page.learners']);
  expect(found, 'the learners page has its records detail').toBeGreaterThan(0);
}

type Opts = { csp?: boolean; notImage?: boolean };
// The server's own page policy, read from its source so this test follows it (crates/server/src/ui.rs `CSP`).
const SERVER_CSP = /const CSP: &str = "([^"]+)";/.exec(readFileSync(new URL('../../../../crates/server/src/ui.rs', import.meta.url), 'utf8'))![1];

async function open(page: Page, base: string, id: string, opts: Opts = {}): Promise<{ seen: string[]; records: Record<string, any> }> {
  if (opts.csp)
    await page.route('**/*', async (r) => {
      if (r.request().resourceType() !== 'document') return r.fallback();
      const res = await r.fetch();
      await r.fulfill({ response: res, headers: { ...res.headers(), 'content-security-policy': SERVER_CSP } });
    });
  const files: any = structuredClone(loadTenant(TENANT));
  withPicture(files);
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
  const seen: string[] = [];
  const can = { edit: true };
  const records: Record<string, any> = {
    'l-1': { id: 'l-1', first_name: 'Ada', last_name: 'Lovelace', status: 'active', picture: { name: 'ada.png', type: 'png', size: PNG.length, sha256: 'ab' }, _can: can },
    'l-2': { id: 'l-2', first_name: 'Grace', last_name: 'Hopper', status: 'active', picture: null, _can: can },
    'l-3': { id: 'l-3', first_name: 'Mary', last_name: 'Somerville', status: 'active', picture: { name: 'mary.png', type: 'png', size: PNG.length, sha256: 'cd' }, _can: can },
  };
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const url = new URL(req.url());
    const [, kind, entity, rid] = url.pathname.split('/').filter(Boolean);
    if (kind === 'files') {
      seen.push(`${req.method()} ${url.pathname} ${req.headers()['authorization'] ? 'token' : 'no token'}`);
      // l-3's picture is not the reader's to read
      if (req.method() === 'GET' && rid === 'l-3') return json(route, 403, { code: 'access.forbidden', params: {} });
      if (req.method() === 'GET') return route.fulfill({ status: 200, contentType: 'image/png', body: opts.notImage ? Buffer.from('no image') : PNG });
      if (req.method() === 'PUT') {
        records[rid].picture = { name: 'new.png', type: 'png', size: PNG.length, sha256: 'ef' };
        return json(route, 200, records[rid].picture);
      }
      records[rid].picture = null;
      return route.fulfill({ status: 204 });
    }
    if (kind === 'meta' && entity === 'learner') {
      const m = meta(entity);
      return json(route, 200, { ...m, fields: [...m.fields, FIELD] });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && rid === 'count') return json(route, 200, { total: 1, by: { status: { active: 1 } } });
    if (kind === 'records' && entity === 'learner' && records[rid]) return json(route, 200, records[rid]);
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=${id}`);
  return { seen, records };
}

test('k-person-picture web: the picture shows before the title, read with the token; an upload shows, a removal gives the initials', async ({ page }) => {
  const { seen } = await open(page, WEB, 'l-1');
  const head = page.locator('img[data-picture="picture"]');
  await expect(head, 'A PERSON\'S PICTURE SHOWS BEFORE THEIR NAME').toHaveAttribute('src', /^data:image\/png;base64,/);
  await expect(head).toHaveAttribute('alt', '');
  const field = page.locator('[data-file="picture"]');
  await field.locator('input[type=file]').setInputFiles({ name: 'new.png', mimeType: 'image/png', buffer: PNG });
  await expect(field.getByText(/new\.png/)).toBeVisible();
  await expect(page.locator('img[data-picture="picture"]'), 'AN UPLOADED PICTURE SHOWS IN THE HEADER').toHaveAttribute('src', /^data:image\/png/);
  await field.getByRole('button', { name: 'Remove the file' }).click();
  await expect(page.locator('img[data-picture="picture"]'), 'A REMOVED PICTURE IS GONE FROM THE HEADER').toHaveCount(0);
  await expect(page.locator('[data-picture="picture"][data-initials]'), 'WITHOUT A PICTURE, THE INITIALS').toHaveText('L');
  expect(seen, 'EVERY PICTURE CALL CARRIES THE TOKEN').toEqual([
    'GET /v1/files/learner/l-1/picture token',
    'PUT /v1/files/learner/l-1/picture token',
    'GET /v1/files/learner/l-1/picture token',
    'DELETE /v1/files/learner/l-1/picture token',
  ]);
});

test('k-person-picture web: no picture, or one the reader may not read, shows the initials', async ({ page }) => {
  await open(page, WEB, 'l-2');
  await expect(page.locator('[data-picture="picture"][data-initials]'), 'NO PICTURE: THE INITIALS').toHaveText('H');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-3`);
  await expect(page.locator('[data-picture="picture"][data-initials]'), 'A REFUSED PICTURE: THE INITIALS').toHaveText('S');
  await expect(page.locator('img[data-picture="picture"]'), 'A REFUSED PICTURE IS NEVER DRAWN').toHaveCount(0);
});

test('k-person-picture native: the picture shows, and without one the initials', async ({ page }) => {
  await open(page, NATIVE, 'l-1');
  await expect(page.getByTestId('picture-picture'), 'NATIVE: A PERSON\'S PICTURE SHOWS').toBeVisible();
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-3`);
  await expect(page.getByTestId('initials-picture'), 'NATIVE: A REFUSED PICTURE GIVES THE INITIALS').toHaveText('S');
});

test('k-person-picture native: an upload shows in the header at once, and a removal gives the initials', async ({ page }) => {
  await open(page, NATIVE, 'l-2');
  await expect(page.getByTestId('initials-picture')).toHaveText('H');
  const field = page.getByTestId('file-picture');
  const chooser = page.waitForEvent('filechooser');
  await field.getByRole('button', { name: 'Upload a file' }).click();
  await (await chooser).setFiles({ name: 'new.png', mimeType: 'image/png', buffer: PNG });
  await expect(page.getByTestId('picture-picture'), 'NATIVE: AN UPLOADED PICTURE SHOWS IN THE HEADER').toBeVisible();
  await field.getByRole('button', { name: 'Remove the file' }).click();
  await expect(page.getByTestId('picture-picture'), 'NATIVE: A REMOVED PICTURE IS GONE FROM THE HEADER').toHaveCount(0);
  await expect(page.getByTestId('initials-picture'), 'NATIVE: WITHOUT A PICTURE, THE INITIALS').toHaveText('H');
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`k-person-picture ${name}: under the server's own page policy the picture is drawn`, async ({ page }) => {
    const violations: string[] = [];
    // image violations only: the native web build's inline styles break the policy on their own, a known matter apart
    page.on('console', (m) => /Content Security Policy/.test(m.text()) && /image|img-src/.test(m.text()) && violations.push(m.text()));
    await open(page, base, 'l-1', { csp: true });
    if (name === 'web') {
      const img = page.locator('img[data-picture="picture"]');
      await expect(img).toHaveAttribute('src', /^data:image\/png/);
      await expect.poll(() => img.evaluate((e: HTMLImageElement) => e.complete && e.naturalWidth), { message: 'THE SERVER\'S POLICY LETS THE PICTURE DRAW' }).toBe(1);
    } else {
      await expect(page.getByTestId('picture-picture'), 'THE SERVER\'S POLICY LETS THE PICTURE DRAW').toBeVisible();
      await expect(page.getByTestId('initials-picture')).toHaveCount(0);
    }
    expect(violations, 'THE SERVER\'S POLICY LETS THE PICTURE DRAW').toEqual([]);
  });

  test(`k-person-picture ${name}: a file that draws no image gives the initials`, async ({ page }) => {
    // The initials also show while the file is read: only once the picture was put on the page and failed do they prove
    // the fallback, so the page records whether a picture element ever appeared.
    const drawn = name === 'web' ? 'img[data-picture="picture"]' : '[data-testid="picture-picture"]';
    await page.addInitScript((sel) => {
      new MutationObserver(() => {
        if (document.querySelector(sel)) (window as any).__pictureTried = true;
      }).observe(document, { subtree: true, childList: true });
    }, drawn);
    await open(page, base, 'l-1', { notImage: true });
    await expect.poll(() => page.evaluate(() => (window as any).__pictureTried === true), { message: 'THE PICTURE WAS TRIED' }).toBe(true);
    const initials = name === 'web' ? page.locator('[data-picture="picture"][data-initials]') : page.getByTestId('initials-picture');
    await expect(initials, 'A PICTURE THAT CANNOT BE DRAWN GIVES THE INITIALS').toHaveText('L');
    await expect(page.locator(drawn)).toHaveCount(0);
  });
}

test('k-person-picture web: a picture uploaded on a record without one, then removed elsewhere, is gone once read again', async ({ page }) => {
  const { records } = await open(page, WEB, 'l-2');
  const field = page.locator('[data-file="picture"]');
  await field.locator('input[type=file]').setInputFiles({ name: 'new.png', mimeType: 'image/png', buffer: PNG });
  await expect(page.locator('img[data-picture="picture"]')).toHaveAttribute('src', /^data:image\/png/);
  records['l-2'].picture = null; // removed by someone else
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-1`);
  await expect(page.locator('img[data-picture="picture"]')).toHaveCount(1);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=l-2`);
  await expect(page.locator('[data-picture="picture"][data-initials]'), 'A PICTURE REMOVED ELSEWHERE IS GONE ONCE THE RECORD IS READ AGAIN').toHaveText('H');
  await expect(page.locator('img[data-picture="picture"]')).toHaveCount(0);
});
