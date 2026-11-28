// Emits the JSON Schema of every authored `ui/1` file type (production: generated from the Rust types).
import { writeFileSync } from 'node:fs';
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
writeFileSync(file, JSON.stringify(out, null, 1) + '\n');
console.log('wrote schema/ui-1.schema.json', JSON.stringify(out).length, 'bytes');
