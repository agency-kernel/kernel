// Row k-call-page-buttons (rule kcpb-1): every button the call block draws is the shared button (`btn`), in every state,
// not only the ones an e2e test reaches; a button whose look is its content (the board's colour swatches) is named here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';

const DIR = new URL('../../web/src/blocks/video-call/', import.meta.url);
const OWN_LOOK = /className=\{`vc-swatch /;

test('every button of the call block carries the shared button class, the colour swatches excepted', () => {
  const bare: string[] = [];
  let seen = 0;
  for (const f of readdirSync(DIR).filter((f) => f.endsWith('.tsx'))) {
    const src = readFileSync(new URL(f, DIR), 'utf8');
    for (const m of src.matchAll(/<button\b[^>]*>/g)) {
      seen++;
      if (OWN_LOOK.test(m[0])) continue;
      const cls = /className="([^"]*)"/.exec(m[0])?.[1] ?? '';
      if (!cls.split(' ').includes('btn')) bare.push(`${f}: ${m[0].slice(0, 90)}`);
    }
  }
  assert.ok(seen >= 20, `the call block's buttons are not read (${seen})`);
  assert.deepEqual(bare, [], 'A CALL BLOCK BUTTON IS NOT THE SHARED BUTTON');
});
