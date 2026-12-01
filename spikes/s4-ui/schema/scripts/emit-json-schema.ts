// Emits the JSON Schema of every authored `ui/1` file type (production: generated from the Rust types). Never edit
// ui-1.schema.json by hand: run this. `--check` writes nothing and fails when the committed file differs (CI).
import { readFileSync, writeFileSync } from 'node:fs';
import { z } from 'zod';
import { Navigation, Page, Screens, Tenant, ThemeOverlay, ClientManifest } from '../src/index.ts';

const out = {
  $schema: 'https://json-schema.org/draft/2020-12/schema',
  title: 'ui/1',
  $defs: Object.fromEntries(
    Object.entries({ Page, Navigation, Screens, Tenant, ThemeOverlay, ClientManifest }).map(([k, s]) => [k, z.toJSONSchema(s, { unrepresentable: 'any' })]),
  ),
};
const file = new URL('../ui-1.schema.json', import.meta.url);
const text = JSON.stringify(out, null, 1) + '\n';
if (process.argv.includes('--check')) {
  if (readFileSync(file, 'utf8') !== text) {
    console.error('schema/ui-1.schema.json is stale: run `npm run schema:emit` (it is generated from schema/src, never edited by hand)');
    process.exit(1);
  }
  console.log('schema/ui-1.schema.json is current');
} else {
  writeFileSync(file, text);
  console.log('wrote schema/ui-1.schema.json', JSON.stringify(out).length, 'bytes');
}
