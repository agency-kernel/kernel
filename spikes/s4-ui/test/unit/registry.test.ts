// The UI registries' contract (runtime/src/registry): the names packs may use for icons, tones and formats, and
// `isKnown`, which the compiler's validator asks. Every name the packs and fixtures use today must stay known.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { FORMAT_NAMES, ICON_NAMES, isKnown, TONE_NAMES } from '@s4/runtime';

const SPIKE = join(import.meta.dirname, '..', '..');
const REPO = join(SPIKE, '..', '..');

test('each registry lists distinct names and isKnown answers from them alone', () => {
  for (const [kind, names] of [['icon', ICON_NAMES], ['tone', TONE_NAMES], ['format', FORMAT_NAMES]] as const) {
    assert.equal(new Set(names).size, names.length, `${kind} names are distinct`);
    for (const n of names) assert.ok(isKnown(kind, n), `${kind} ${n} is known`);
  }
  assert.ok(ICON_NAMES.length >= 70 && ICON_NAMES.length <= 80, 'the decided set (about 45), the names in use and the admin set (G-PCA2-3)');
  for (const t of ['success', 'warning', 'danger', 'info', 'neutral', 'brand']) assert.ok(isKnown('tone', t));
  for (let i = 1; i <= 8; i++) assert.ok(isKnown('tone', `category.${i}`));
  assert.equal(isKnown('tone', 'category.9'), false);
});

test('unknown names, unknown kinds and prototype keys are never known', () => {
  for (const n of ['', 'nope', 'constructor', 'toString', '__proto__', 'Calendar', ' calendar']) {
    for (const k of ['icon', 'tone', 'format'] as const) assert.equal(isKnown(k, n), false, `${k} ${JSON.stringify(n)}`);
  }
  assert.equal(isKnown('icon', 'badge'), false, 'a format name is not an icon');
  assert.equal(isKnown('format', 'calendar'), false, 'an icon name is not a format');
  for (const k of ['widget', 'constructor', '__proto__', 'hasOwnProperty']) assert.equal(isKnown(k as any, 'calendar'), false, k);
});

/** Every `icon:` and column `format:` value in the YAML under `dir`. */
function used(dir: string, out: { icon: Set<string>; format: Set<string> }) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) used(p, out);
    else if (/\.ya?ml$/.test(n)) walk(parse(readFileSync(p, 'utf8')), out);
  }
  return out;
}
function walk(v: unknown, out: { icon: Set<string>; format: Set<string> }, inUi = false) {
  if (Array.isArray(v)) return v.forEach((x) => walk(x, out, inUi));
  if (!v || typeof v !== 'object') return;
  const o = v as Record<string, unknown>;
  const ui = inUi || o.format === 'ui/1';
  if (typeof o.icon === 'string') out.icon.add(o.icon);
  // A document's own `format` (ui/1, blueprint/1...) is not a display format; inside a ui/1 file, a string one is.
  if (ui && typeof o.format === 'string' && !o.format.includes('/')) out.format.add(o.format);
  for (const x of Object.values(o)) walk(x, out, ui);
}

test('every icon and format the packs and fixtures use is in its registry', () => {
  const out = { icon: new Set<string>(), format: new Set<string>() };
  used(join(SPIKE, 'fixtures'), out);
  used(join(REPO, 'packs'), out);
  assert.ok(out.icon.size > 0 && out.format.size > 0, 'the scan found icons and formats');
  for (const i of out.icon) assert.ok(isKnown('icon', i), `icon ${i} is known`);
  for (const f of out.format) assert.ok(isKnown('format', f), `format ${f} is known`);
});

test('every icon name has a shape, and only registry names do', async () => {
  const { ICON_SHAPES, iconShape } = await import('@s4/runtime');
  assert.deepEqual(Object.keys(ICON_SHAPES).sort(), [...ICON_NAMES].sort());
  for (const n of ICON_NAMES) {
    const s = iconShape(n);
    assert.ok(s && s.length > 0, `${n} has a shape`);
    for (const [tag, attrs] of s!) {
      assert.ok(['path', 'circle', 'rect', 'line', 'polyline', 'polygon'].includes(tag), `${n}: ${tag}`);
      for (const [k, v] of Object.entries(attrs)) assert.match(`${k}=${v}`, /^[a-z][a-z0-9]*=[-0-9.,a-zA-Z ]+$/, `${n}: plain geometry only`);
    }
  }
  assert.equal(iconShape('gear'), iconShape('settings'), 'gear is an alias of settings');
  for (const n of ['nope', '__proto__', 'constructor', 'toString']) assert.equal(iconShape(n), null, n);
});
