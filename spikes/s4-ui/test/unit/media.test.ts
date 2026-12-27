// media@1 (block B7): a link or thumbnail follows kernel D11's `https_or_asset` format (an `asset:` path of
// [a-z0-9_-] names joined by single dots and slashes, or https with a DNS host whose last label starts with a letter,
// no port, `@` or trailing dot), on a declared host (exact name), never an IP literal or localhost; everything else
// is plain text with no link and no image. The block itself is
// pruned with its query like any data block.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, MEDIA_ADDRESS, type ScreenDoc } from '@s4/schema';
import { allowedUrl, CARD_MIN, cardsOf, columnsOf } from '../../web/src/blocks/media/logic.ts';
import { bundleFor, core } from './helpers.ts';

const HOSTS = ['media.example.org', 'video.example.net'];

test('allowed: https on a declared host, or an asset: path (kernel D11 https_or_asset)', () => {
  assert.equal(allowedUrl('https://media.example.org/a/b.jpg?w=1', HOSTS), 'https://media.example.org/a/b.jpg?w=1');
  assert.equal(allowedUrl('https://video.example.net/watch', HOSTS), 'https://video.example.net/watch');
  assert.equal(allowedUrl('https://media.example.org', HOSTS), 'https://media.example.org/');
  // percent escapes stay on the host (D11 accepts them; the parser resolves `%2e%2e` within the path)
  assert.equal(allowedUrl('https://media.example.org/%40x/%2e%2e/y', HOSTS), 'https://media.example.org/y');
  assert.equal(allowedUrl('asset:gallery/intro-1.png', HOSTS), 'assets/gallery/intro-1.png');
  assert.equal(allowedUrl('asset:a_b/c-d/e.f.webp', HOSTS), 'assets/a_b/c-d/e.f.webp');
});

// One test per refusal, each named uniquely, so a mutation of one rule fails its own assertion only.
const none = (vs: unknown[], hosts: readonly string[] = HOSTS) => vs.filter((v) => allowedUrl(v, hosts) !== null);

test('refusal 1, schemes: only https (and asset:) open', () => {
  assert.deepEqual(none(['javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,<script>alert(1)</script>', 'data:image/png;base64,AAAA', 'http://media.example.org/x', 'HTTPS://media.example.org/x', ' https://media.example.org/x', 'ftp://media.example.org/x', 'file:///etc/passwd', '//media.example.org/x', '/assets/x.png', 'assets/x.png']), []);
});

test('refusal 2, at sign: an @ anywhere refuses the URL', () => {
  assert.deepEqual(none(['https://media.example.org@evil.example/x', 'https://good.example.test@evil.example.test/', 'https://user@media.example.org/x', 'https://user:pw@media.example.org/x', 'https://media.example.org/x?u=a@b', 'https://media.example.org/@x'], [...HOSTS, 'good.example.test']), []);
});

test('refusal 2b, path characters: no whitespace, quote, parenthesis or backslash', () => {
  assert.deepEqual(none(['https://media.example.org/a b', 'https://media.example.org/a"b', "https://media.example.org/a'b", 'https://media.example.org/a(b)', 'https://media.example.org/a\\b', 'https://media.example.org\\evil.example/x']), []);
});

test('refusal 3, hosts: only a declared host, by exact name', () => {
  assert.deepEqual(none(['https://evil.example/x', 'https://media.example.org.evil.example/x', 'https://sub.media.example.org/x', 'https://MEDIA.example.org/x']), []);
  assert.equal(allowedUrl('https://media.example.org/x', []), null, 'no declared host: nothing opens');
});

test('refusal 3b, port: no explicit port, https\' own :443 included (as D11)', () => {
  assert.deepEqual(none(['https://media.example.org:8443/x', 'https://media.example.org:80/x', 'https://media.example.org:443/x', 'https://video.example.net:1/x']), []);
});

test('refusal 4, local: IP literals and localhost never open, even when declared', () => {
  const declared = [...HOSTS, '127.0.0.1', '10.0.0.8', 'localhost', 'app.localhost', 'a.b.localhost', '[::1]'];
  assert.deepEqual(none(['https://127.0.0.1/x', 'https://10.0.0.8/x', 'https://[::1]/x', 'https://localhost/x', 'https://app.localhost/x', 'https://a.b.localhost/x', 'https://2130706433/x', 'https://0x7f000001/x', 'https://0x7f.1/x', 'https://0177.0.0.1/x'], declared), []);
});

test('refusal 4b, trailing dot: a host with a trailing dot never opens, even when declared with it (as D11)', () => {
  const declared = [...HOSTS, 'media.example.org.', 'video.example.net.', 'localhost.', 'app.localhost.', 'localhost..', '127.0.0.1..'];
  assert.deepEqual(none(['https://media.example.org./x', 'https://video.example.net./watch', 'https://media.example.org../x', 'https://localhost./x', 'https://app.localhost./x', 'https://localhost../x', 'https://127.0.0.1./x', 'https://127.0.0.1../x', 'https://0x7f.1./x', 'https://media.example.org.:443/x'], declared), []);
});

test('refusal 4c, ip pattern: the D11 pattern alone refuses IP literals, hex forms included', () => {
  for (const v of ['https://127.0.0.1/x', 'https://10.0.0.8/x', 'https://127.0.0.0x1/x', 'https://0x7f.0.0.0x1/x', 'https://169.254.169.0xfe/x', 'https://0x7f.1/x', 'https://2130706433/x', 'https://[::1]/x', 'https://[::ffff:7f00:1]/x'])
    assert.equal(MEDIA_ADDRESS.test(v), false, v);
});

test('refusal 5a, asset charset: [a-z0-9_-] names only', () => {
  assert.deepEqual(none(['asset:A.PNG', 'asset:Ab.png', 'asset:a b.png', 'asset:a.png?x=1', 'asset:a%2e%2e/b', 'asset:https://evil.example/x', 'asset:', 'asset:a\\b.png', 'asset:a~b.png']), []);
});

test('refusal 5b, asset segments: names joined by single dots and slashes (no .., no . segment, no leading or empty /)', () => {
  assert.deepEqual(none(['asset:../secrets.txt', 'asset:a/../../b.png', 'asset:/etc/passwd', 'asset:a//b.png', 'asset:./a.png', 'asset:a/.', 'asset:a/', 'asset:a..b', 'asset:a/.b', 'asset:a./b']), []);
});

test('refused: anything that is not a string', () => {
  assert.deepEqual(none(['', 42, null, undefined, {}, 'https://media.example.org/' + 'x'.repeat(2000)]), []);
});

const hostsOk = (h: string) => BLOCK_PROPS['media@1'].safeParse({ query: 'q.learners.list', fields: { url: 'email', title: 'last_name' }, hosts: [h] }).success;

test('schema hosts a, not local: never an IP literal or localhost (the same predicate as the renderer)', () => {
  for (const h of HOSTS) assert.ok(hostsOk(h), h);
  for (const h of ['127.0.0.1', '10.0.0.8', '0x7f.1', 'app.localhost', 'a.localhost.test.localhost', '0x7f.0x0.0x0.0x1', '127.1.0.1']) assert.ok(!hostsOk(h), `schema must refuse ${h}`);
});

test('schema hosts b, shape: dotted names of [a-z0-9-] only, no empty label, no trailing dot, no edge hyphen', () => {
  for (const h of ['a-b.example.org', 'x1.y2', '1.example.org']) assert.ok(hostsOk(h), h);
  for (const h of ['localhost', 'localhost.', 'app.localhost.', 'media.example.org.', 'a..b', '.a.b', 'https://media.example.org', 'Media.example.org', '-.-', 'a-.b', '-a.b', 'a.b-', '2130706433', 'a_b.example.org', 'example.1a', 'example.test1.9']) assert.ok(!hostsOk(h), `schema must refuse ${h}`);
});

test('cards: a title always (else the row is left out); link and thumbnail only where allowed', () => {
  const f = { url: 'url', title: 'name', description: 'about', thumbnail: 'thumb' };
  const cards = cardsOf(
    [
      { id: 'a', name: 'Intro', about: 'Two minutes', url: 'https://video.example.net/1', thumb: 'asset:t/1.jpg' },
      { id: 'b', name: 'Trap', url: 'javascript:alert(1)', thumb: 'https://evil.example/t.jpg' },
      { id: 'c', name: '', url: 'https://video.example.net/2' },
    ],
    f,
    HOSTS,
  );
  assert.deepEqual(cards, [
    { id: 'a', title: 'Intro', description: 'Two minutes', href: 'https://video.example.net/1', thumb: 'assets/t/1.jpg' },
    { id: 'b', title: 'Trap', href: null, thumb: null },
  ]);
});

test('schema: variants; the block goes with its query', () => {
  const s = BLOCK_PROPS['media@1'];
  const base = { query: 'q.learners.list', fields: { url: 'email', title: 'last_name' } };
  assert.ok(s.safeParse({ ...base, hosts: HOSTS, variant: 'gallery' }).success);
  assert.ok(!s.safeParse({ ...base, variant: 'carousel' }).success);
  const t = 'oakridge-tutoring';
  const add = (f: any) => f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'media', block: 'media@1', props: { ...base, hosts: HOSTS } });
  const has = (b: any) => {
    let found = false;
    walkDoc((compileScreen(b, { roles: ['manager'], size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as ScreenDoc).root, (n) => n.type === 'block' && n.id === 'media' && (found = true));
    return found;
  };
  assert.equal(has(bundleFor(t, add).bundle), true);
  assert.equal(has(bundleFor(t, (f) => (add(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== 'q.learners.list')))).bundle), false);
});

test('columns: as many as fit, one at least, and the widths of the web\'s stylesheet', () => {
  const css = readFileSync(new URL('../../web/src/blocks/media/styles.css', import.meta.url), 'utf8');
  for (const [variant, min] of Object.entries(CARD_MIN)) assert.match(css, new RegExp(`\\.media-${variant} ul \\{[^}]*min\\(100%, ${min}px\\)`), `ONE WIDTH FOR WEB AND PHONE: ${variant}`);
  assert.deepEqual(columnsOf(0, 'cards', 12), { count: 1, width: 0 }, 'not measured yet');
  assert.deepEqual([571, 572].map((w) => columnsOf(w, 'cards', 12).count), [1, 2]);
  assert.deepEqual(columnsOf(343, 'gallery', 12), { count: 2, width: 165 });
});
