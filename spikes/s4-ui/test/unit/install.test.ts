// The installable phone app (f-phone-app): the tenant's manifest and icons the compiler writes, and the selection the
// web app keeps on the device for a launch from the home screen (never the token).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { inflateSync } from 'node:zlib';
import { hexRgb, installFiles, manifestFor, squarePng } from '../../compiler/src/install.ts';
import { SELECTION_KEY, selectionSearch } from '../../web/src/install.ts';

const theme = { 'color.brand.primary': '#b4441f', 'color.surface.base': '#fffaf3' };

test('the manifest comes from the tenant: name, colours, start address with the tenant, brand icon', () => {
  const m = manifestFor({ tenant: 'acme', name: 'Acme Care', theme, brandIcon: 'brand/acme/assets/mark.svg' }) as any;
  assert.equal(m.name, 'Acme Care');
  assert.equal(m.display, 'standalone');
  assert.equal(m.start_url, '../../?tenant=acme');
  assert.equal(m.scope, '../../');
  assert.equal(m.theme_color, '#b4441f');
  assert.equal(m.background_color, '#fffaf3');
  assert.deepEqual(m.icons.map((i: any) => i.sizes), ['192x192', '512x512', 'any']);
  assert.equal(m.icons[2].src, '../../brand/acme/assets/mark.svg');
  // no brand file, or a raster one: the two PNGs only
  assert.equal((manifestFor({ tenant: 'acme', name: 'A', theme }) as any).icons.length, 2);
});

test('the PNG icon is a valid square of the primary colour', () => {
  const png = squarePng(4, [180, 68, 31]);
  assert.deepEqual([...png.subarray(0, 8)], [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  assert.equal(png.readUInt32BE(16), 4);
  assert.equal(png.readUInt32BE(20), 4);
  const idat = png.indexOf('IDAT');
  const pixels = inflateSync(png.subarray(idat + 4, idat + 4 + png.readUInt32BE(idat - 4)));
  assert.equal(pixels.length, 4 * (1 + 4 * 3));
  assert.deepEqual([...pixels.subarray(1, 4)], [180, 68, 31]);
  const files = installFiles({ tenant: 'acme', name: 'A', theme: { 'color.brand.primary': 'rgb(1 2 3)' } });
  assert.deepEqual(Object.keys(files), ['app.webmanifest', 'app-icon-192.png', 'app-icon-512.png']);
  assert.equal(hexRgb('rgb(1 2 3)'), null);
  assert.deepEqual(hexRgb('#abc'), [0xaa, 0xbb, 0xcc]);
});

function memory() {
  const m = new Map<string, string>();
  return { m, store: { get: (k: string) => m.get(k) ?? null, set: (k: string, v: string) => void m.set(k, v), remove: (k: string) => void m.delete(k) } };
}

test('an address with roles is kept on the device; a launch without roles takes it', () => {
  const { m, store } = memory();
  const signIn = '?tenant=acme&roles=tutor%2Bparent&client=web-1&locale=fr';
  assert.equal(selectionSearch(signIn, store), signIn);
  assert.deepEqual(JSON.parse(m.get(SELECTION_KEY)!), { tenant: 'acme', roles: 'tutor+parent', client: 'web-1', locale: 'fr' });
  const p = new URLSearchParams(selectionSearch('?tenant=acme', store));
  assert.deepEqual([p.get('tenant'), p.get('roles'), p.get('locale')], ['acme', 'tutor+parent', 'fr']);
  assert.equal(new URLSearchParams(selectionSearch('', store)).get('roles'), 'tutor+parent');
});

test('another tenant, a broken or missing kept value: the address as it is', () => {
  const { m, store } = memory();
  assert.equal(selectionSearch('?tenant=acme', store), '?tenant=acme');
  selectionSearch('?tenant=acme&roles=tutor', store);
  assert.equal(selectionSearch('?tenant=other', store), '?tenant=other');
  m.set(SELECTION_KEY, '{not json');
  assert.equal(selectionSearch('?tenant=acme', store), '?tenant=acme');
  m.set(SELECTION_KEY, JSON.stringify({ roles: 'tutor' }));
  assert.equal(selectionSearch('?tenant=acme', store), '?tenant=acme');
});

test('the token is never kept: only the four selection keys are', () => {
  const { m, store } = memory();
  selectionSearch('?tenant=acme&roles=tutor&token=abc&scheme=dark', store);
  assert.deepEqual(Object.keys(JSON.parse(m.get(SELECTION_KEY)!)).sort(), ['roles', 'tenant']);
});
