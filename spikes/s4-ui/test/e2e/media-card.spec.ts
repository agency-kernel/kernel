// media-card@1 (gap G100) in the browser: media items as cards, an image with its caption as alt text, a video with a
// keyboard-reachable play button that loads the player, a status badge with the state's label; an address on a host
// the block does not list (or with user info) is never requested and its card says so; a pack asset loads from the
// asset base relative to the page; a video loads nothing before play. Native harness: the same cards, but no pack
// asset (the note instead). The page is added to oakridge (test/media-cards.ts); the records API and the media host are mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { addMediaPage, MEDIA_HOST, MEDIA_PAGE_ID } from '../media-cards';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
// a 1x1 PNG
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

async function setUp(page: Page) {
  const files: any = addMediaPage(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const rows = [
    { id: 'm1', name: 'Blue sky', url: `https://${MEDIA_HOST}/sky.png`, kind: 'background', status: 'active' },
    { id: 'm2', name: 'Welcome tour', url: `https://${MEDIA_HOST}/welcome.mp4`, kind: 'video', status: 'archived' },
    { id: 'm3', name: 'Elsewhere', url: 'https://unknown.example.test/x.png', kind: 'background', status: 'active' },
    { id: 'm4', name: 'Tricky', url: `https://${MEDIA_HOST}@unknown.example.test/y.png`, kind: 'background', status: 'active' },
    { id: 'm5', name: 'Pack sky', url: 'asset:backgrounds/sky_1.png', kind: 'background', status: 'active' },
    { id: 'm7', name: 'Our own sky', url: null, picture: { name: 'sky.png', type: 'png', size: PNG.length, sha256: 'd7' }, kind: 'background', status: 'active' },
    { id: 'm8', name: 'Broken', url: null, picture: { name: 'x.png', type: 'png', size: 3, sha256: 'd8' }, kind: 'background', status: 'active' },
    { id: 'm9', name: 'Nothing yet', url: null, picture: null, kind: 'background', status: 'active' },
    { id: 'm6', name: 'Pack tour', url: 'asset:tour.mp4', kind: 'video', status: 'active' },
  ];
  const read: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    if (u.pathname.startsWith('/v1/files/')) {
      read.push(`${route.request().headers().authorization?.split(' ')[0]} ${u.pathname}`);
      return u.pathname.includes('/m7/') ? route.fulfill({ status: 200, contentType: 'image/png', body: PNG }) : json(route, 404, { code: 'record.not_found' });
    }
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && entity === 'media_item' && !id) return json(route, 200, { items: rows, total: rows.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const media: string[] = [];
  await page.route(`https://${MEDIA_HOST}/**`, (route) => (media.push(route.request().url()), route.fulfill({ status: 200, contentType: route.request().url().endsWith('.png') ? 'image/png' : 'video/mp4', body: route.request().url().endsWith('.png') ? PNG : Buffer.alloc(0) })));
  // pack assets, wherever the page resolves `asset_base` (assets/)
  const assets: string[] = [];
  // (only media files: the app's own built bundles are under /assets/ too)
  await page.route((u) => /\/assets\/.*\.(png|mp4)$/.test(u.pathname), (route) => (assets.push(route.request().url()), route.fulfill({ status: 200, contentType: route.request().url().endsWith('.png') ? 'image/png' : 'video/mp4', body: route.request().url().endsWith('.png') ? PNG : Buffer.alloc(0) })));
  const unknown: string[] = [];
  await page.route('https://unknown.example.test/**', (route) => (unknown.push(route.request().url()), route.abort()));
  return { media, assets, unknown, read };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${MEDIA_PAGE_ID}`);
  return errors;
}

test('web: image and video cards with captions, alt text and badges; an unlisted host is never requested', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 900 });
  const net = await setUp(page);
  const errors = await open(page, WEB);
  const region = page.getByRole('region', { name: 'Media' });
  await expect(region.getByRole('listitem')).toHaveCount(9);
  // the image: alt text from its caption, loaded from the listed host
  await expect(region.getByRole('img', { name: 'Blue sky' })).toBeVisible();
  await expect.poll(() => net.media).toContain(`https://${MEDIA_HOST}/sky.png`);
  // the badges carry the state labels
  await expect(region.locator('li[data-id="m1"] .mc-badge')).toHaveText('Active');
  await expect(region.locator('li[data-id="m2"] .mc-badge')).toHaveText('Archived');
  // unlisted addresses: no media element, a note, and never a request
  for (const id of ['m3', 'm4']) {
    await expect(region.locator(`li[data-id="${id}"] img, li[data-id="${id}"] video`)).toHaveCount(0);
    await expect(region.locator(`li[data-id="${id}"]`)).toContainText('Not shown');
  }
  // a pack asset image loads from asset_base relative to the page
  const assetUrl = (path: string) => new URL(`assets/${path}`, page.url()).href;
  await expect(region.getByRole('img', { name: 'Pack sky' })).toBeVisible();
  await expect.poll(() => net.assets).toContain(assetUrl('backgrounds/sky_1.png'));
  // an uploaded picture is read with the person's sign-in and drawn; one that cannot be read, or not there yet, says so
  const own = region.getByRole('img', { name: 'Our own sky' });
  await expect(own).toBeVisible();
  await own.scrollIntoViewIfNeeded();
  await expect.poll(() => own.evaluate((c) => (c as HTMLCanvasElement).width)).toBe(1);
  expect(net.read).toContain('Bearer /v1/files/media_item/m7/picture');
  await expect(region.locator('li[data-id="m8"]')).toContainText('This picture could not be loaded.');
  await expect(region.locator('li[data-id="m9"]')).toContainText('No picture yet.');
  // videos load nothing before play: no request for either video
  await page.waitForTimeout(300);
  expect(net.media.filter((u) => u.endsWith('.mp4'))).toEqual([]);
  expect(net.assets.filter((u) => u.endsWith('.mp4'))).toEqual([]);
  // keyboard: Tab from one play button reaches the next; Enter loads the player
  const play = region.getByRole('button', { name: 'Play Welcome tour' });
  await play.focus();
  await page.keyboard.press('Tab');
  await expect(region.getByRole('button', { name: 'Play Pack tour' })).toBeFocused();
  await play.focus();
  await page.keyboard.press('Enter');
  await expect(region.locator('li[data-id="m2"] video')).toHaveAttribute('src', `https://${MEDIA_HOST}/welcome.mp4`);
  await region.getByRole('button', { name: 'Play Pack tour' }).press('Enter');
  await expect(region.locator('li[data-id="m6"] video')).toHaveAttribute('src', 'assets/tour.mp4');
  await expect.poll(() => net.assets).toContain(assetUrl('tour.mp4'));
  await page.waitForTimeout(300);
  expect(net.unknown).toEqual([]);
  expect(errors).toEqual([]);
});

test('native: the same cards; an unlisted host is never requested', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const net = await setUp(page);
  const errors = await open(page, NATIVE);
  const region = page.getByRole('region', { name: 'Media' });
  await expect(region.getByRole('listitem')).toHaveCount(9);
  await expect(region.getByRole('button', { name: 'Play Welcome tour' })).toBeVisible();
  // the two unlisted addresses and the two pack assets (no asset base on a device): a note, no media
  await expect(region.getByText('Not shown: this address is not allowed here.')).toHaveCount(4);
  await expect(region.getByRole('img', { name: 'Our own sky' })).toBeVisible();
  await expect(region.getByText('This picture could not be loaded.')).toHaveCount(1);
  await expect(region.getByText('No picture yet.')).toHaveCount(1);
  await expect(region.getByRole('button', { name: 'Play Pack tour' })).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(net.unknown).toEqual([]);
  expect(net.assets).toEqual([]);
  expect(errors).toEqual([]);
});
