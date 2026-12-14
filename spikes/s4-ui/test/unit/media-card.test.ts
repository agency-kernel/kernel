// media-card@1 (gap G100): a card loads an address only when it is https on a listed host or a plain pack asset under
// the asset base; rows become cards with the video kinds marked; the schema refuses loose hosts and asset bases; the
// compiler sends the block only with its query.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, type ScreenDoc } from '@s4/schema';
import { cardsOf, loadable } from '../../web/src/blocks/media-card/logic.ts';
import { addMediaPage, MEDIA_NODE, MEDIA_PAGE_ID, MEDIA_QUERY } from '../media-cards.ts';
import { bundleFor, core } from './helpers.ts';

const H = ['media.example.test'];

test('only https on a listed host, or a plain pack asset under the base, is loaded', () => {
  assert.equal(loadable('https://media.example.test/a.jpg', H, 'assets/'), 'https://media.example.test/a.jpg');
  assert.equal(loadable('https://media.example.test./a.jpg', H, undefined), 'https://media.example.test./a.jpg', 'one trailing dot is the same host');
  assert.equal(loadable('asset:backgrounds/sky_1.jpg', H, 'assets/'), 'assets/backgrounds/sky_1.jpg');
  for (const bad of [
    'https://evil.example.test/a.jpg', // a host not listed
    'https://media.example.test.evil.example.test/a.jpg',
    'https://good.example.test@evil.example.test/', // user info
    'https://media.example.test@evil.example.test/',
    'https://evil.example.test/@media.example.test',
    'https://media.example.test:8443/a.jpg', // a port
    'http://media.example.test/a.jpg',
    'javascript:alert(1)',
    'data:image/png;base64,AAAA',
    '//media.example.test/a.jpg',
    '/a.jpg',
    'HTTPS://media.example.test/a.jpg',
    'https:\\\\evil.example.test\\a.jpg',
    'asset:../secret.jpg',
    'asset:/etc/passwd',
    'asset:Upper.jpg',
    'asset:a b.jpg',
  ])
    assert.equal(loadable(bad, H, 'assets/'), null, bad);
  assert.equal(loadable('asset:sky.jpg', H, undefined), null, 'no asset base: assets are not loaded');
  assert.equal(loadable(42, H, 'assets/'), null);
});

test('rows become cards: caption, video by kind, status; rows without an id are left out', () => {
  const rows = [
    { id: 'm1', name: 'Sky', url: 'asset:sky.jpg', kind: 'background', status: 'active' },
    { id: 'm2', name: 'Welcome', url: 'https://media.example.test/w.mp4', kind: 'video', status: 'archived' },
    { id: 'm3', name: null, url: 'https://evil.example.test/x.jpg', kind: 'background' },
    { name: 'No id', url: 'asset:x.jpg' },
  ];
  assert.deepEqual(cardsOf(rows, { url: 'url', caption: 'name', kind: 'kind', status: 'status' }, { hosts: H, assetBase: 'assets/' }), [
    { id: 'm1', caption: 'Sky', src: 'assets/sky.jpg', video: false, status: 'active' },
    { id: 'm2', caption: 'Welcome', src: 'https://media.example.test/w.mp4', video: true, status: 'archived' },
    { id: 'm3', caption: '', src: null, video: false, status: null },
  ]);
});

test('schema: exact lowercase hosts, a relative asset base', () => {
  const s = BLOCK_PROPS['media-card@1'];
  assert.ok(s.safeParse(MEDIA_NODE.props).success);
  for (const host of ['*.example.test', 'Example.test', 'example.test:443', 'example.test.', 'user@example.test', 'localhost'])
    assert.ok(!s.safeParse({ ...MEDIA_NODE.props, hosts: [host] }).success, host);
  for (const base of ['/assets/', '../assets/', 'https://cdn.example.test/', 'assets'])
    assert.ok(!s.safeParse({ ...MEDIA_NODE.props, asset_base: base }).success, base);
  assert.ok(!s.safeParse({ ...MEDIA_NODE.props, fields: { url: 'url' } }).success);
});

test('the block is sent only with its query', () => {
  const t = 'oakridge-tutoring';
  const doc = (b: any) => compileScreen(b, { roles: ['manager'], size: 'large', client: core.clients[0], locale: 'en', route: MEDIA_PAGE_ID }).doc as ScreenDoc;
  const block = (d: ScreenDoc) => {
    let out: any;
    walkDoc(d.root, (n) => n.type === 'block' && n.id === 'media' && (out = n));
    return out;
  };
  const all = bundleFor(t, (f) => addMediaPage(f));
  assert.deepEqual(all.errors, []);
  assert.ok(block(doc(all.bundle)));
  const noQuery = bundleFor(t, (f) => (addMediaPage(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== MEDIA_QUERY)))).bundle;
  assert.equal(block(doc(noQuery)), undefined);
});
