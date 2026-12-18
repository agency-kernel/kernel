// G-PCB-9: the app build copies a pack's `media/` files under assets/, where `asset:<path>` rows load from (media@1,
// media-card@1). Only asset paths of a media type, only plain files inside the pack's media folder, and a path two
// packs ship is refused rather than overwritten.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { copyPackMedia, mediaPathOk } from '@s4/compiler';
import { allowedUrl } from '../../web/src/blocks/media/logic.ts';
import { loadable } from '../../web/src/blocks/media-card/logic.ts';

const SPIKE = join(import.meta.dirname, '..', '..');
const put = (p: string, body = 'x') => {
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, body);
};

test('media path: an asset path a row may address, of a media type', () => {
  for (const ok of ['sky.png', 'backgrounds/sky_1.jpg', 'videos/intro-1.mp4', 'a.b/c.webp', 'tour.vtt']) assert.ok(mediaPathOk(ok), ok);
  for (const bad of ['index.js', 'app.css', 'page.html', 'logo.svg', 'Sky.png', 'a b.png', 'noext', 'a..b.png', '.hidden.png', 'a/.x/b.png', 'x.PNG', 'x.png.js'])
    assert.ok(!mediaPathOk(bad), bad);
});

test('the build copies a pack media folder under assets/, where the renderers load asset: rows from', () => {
  const t = mkdtempSync(join(tmpdir(), 'media-'));
  put(join(t, 'pack', 'media', 'backgrounds', 'sky_1.png'), 'png');
  put(join(t, 'pack', 'media', 'tour.mp4'), 'mp4');
  const r = copyPackMedia('p', join(t, 'pack', 'media'), join(t, 'out'));
  assert.deepEqual(r, { copied: ['backgrounds/sky_1.png', 'tour.mp4'], refused: [] });
  // the URL each renderer asks for is the file the build wrote
  assert.equal(allowedUrl('asset:backgrounds/sky_1.png', []), 'assets/backgrounds/sky_1.png');
  assert.equal(loadable('asset:tour.mp4', [], 'assets/'), 'assets/tour.mp4');
  assert.equal(readFileSync(join(t, 'out', 'assets/backgrounds/sky_1.png'), 'utf8'), 'png');
  assert.equal(readFileSync(join(t, 'out', 'assets/tour.mp4'), 'utf8'), 'mp4');
  // no media folder: nothing to copy, nothing refused
  assert.deepEqual(copyPackMedia('p', join(t, 'none'), join(t, 'out')), { copied: [], refused: [] });
});

test('refusals: a non-media or badly named file, a link out of the media folder or to nothing', () => {
  const t = mkdtempSync(join(tmpdir(), 'media-'));
  const media = join(t, 'pack', 'media');
  put(join(t, 'secret.png'), 'secret');
  put(join(media, 'ok.png'));
  put(join(media, 'index-abc.js'));
  put(join(media, 'Big.PNG'));
  symlinkSync(join(t, 'secret.png'), join(media, 'out.png'));
  symlinkSync(join(t, 'nowhere.png'), join(media, 'gone.png'));
  const r = copyPackMedia('p', media, join(t, 'out'));
  assert.deepEqual(r.copied, ['ok.png']);
  assert.deepEqual(r.refused, [
    'Big.PNG: not an asset path of a media type',
    "gone.png: not a file inside the pack's media folder",
    'index-abc.js: not an asset path of a media type',
    "out.png: not a file inside the pack's media folder",
  ]);
  assert.ok(!existsSync(join(t, 'out', 'assets', 'out.png')), 'nothing copied for a link out');
  assert.ok(!existsSync(join(t, 'out', 'assets', 'index-abc.js')), 'never a script under assets/');
});

test('two packs: the second one shipping the same asset path is refused and the first file stays', () => {
  const t = mkdtempSync(join(tmpdir(), 'media-'));
  put(join(t, 'a', 'media', 'sky.png'), 'a');
  put(join(t, 'b', 'media', 'sky.png'), 'b');
  const taken = new Map<string, string>();
  assert.deepEqual(copyPackMedia('a', join(t, 'a', 'media'), join(t, 'out'), taken).copied, ['sky.png']);
  assert.deepEqual(copyPackMedia('b', join(t, 'b', 'media'), join(t, 'out'), taken).refused, ['sky.png: also shipped by pack a']);
  assert.equal(readFileSync(join(t, 'out', 'assets', 'sky.png'), 'utf8'), 'a');
});

test('the product build of a tenant copies its pack media, and stops on a refused file', (t2) => {
  const t = mkdtempSync(join(tmpdir(), 'media-app-'));
  // a fixture tenant on a copy of the tutoring pack in a pack root of its own (the kernel's packs are searched first)
  const tenants = join(t, 'tenants');
  const roots = join(t, 'packs');
  mkdirSync(tenants);
  mkdirSync(roots);
  spawnSync('cp', ['-r', join(SPIKE, 'fixtures', 'tenants', 'oakridge-tutoring'), tenants]);
  spawnSync('cp', ['-r', join(SPIKE, '..', '..', 'packs', 'tutoring'), join(roots, 'tutoring-media')]);
  const yaml = join(tenants, 'oakridge-tutoring', 'tenant.yaml');
  writeFileSync(yaml, readFileSync(yaml, 'utf8').replace(/^pack: tutoring$/m, 'pack: tutoring-media'));
  put(join(roots, 'tutoring-media', 'media', 'backgrounds', 'sky_1.png'), 'png');
  const out = join(SPIKE, 'out', `test-pack-media-${process.pid}`);
  const build = () =>
    spawnSync('npx', ['tsx', 'compiler/src/cli.ts', '--product', '--tenants', tenants, '--pack-root', roots, '--tenant', 'oakridge-tutoring', '--out', out], { cwd: SPIKE, encoding: 'utf8' });
  t2.after(() => rmSync(out, { recursive: true, force: true }));
  const ok = build();
  assert.equal(ok.status, 0, ok.stderr);
  assert.equal(readFileSync(join(out, 'assets', 'backgrounds', 'sky_1.png'), 'utf8'), 'png');
  put(join(roots, 'tutoring-media', 'media', 'run.js'), 'alert(1)');
  const bad = build();
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, /pack tutoring-media media refused: run\.js: not an asset path of a media type/);
});
