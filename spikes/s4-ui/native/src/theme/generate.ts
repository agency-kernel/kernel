// Writes the native themes from the design-token file (`npm run theme:native`); `--check` fails when a committed
// file differs from what it would write. A token the native theme does not know, or a value that is not
// platform-neutral, fails both with the token's name.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { loadCore } from '@s4/compiler';
import { buildNativeThemes, generatedFiles } from './build.ts';
import { TokenError } from './tokens.ts';

const HERE = import.meta.dirname;

export function main(argv: string[]): number {
  const check = argv.includes('--check');
  const core = loadCore();
  let files: Record<string, string>;
  try {
    files = generatedFiles(buildNativeThemes(core.tokens, core.resolver));
  } catch (e) {
    if (!(e instanceof TokenError)) throw e;
    console.error(e.message);
    return 1;
  }
  const stale: string[] = [];
  for (const [rel, content] of Object.entries(files)) {
    const path = join(HERE, rel);
    let old: string | null = null;
    try {
      old = readFileSync(path, 'utf8');
    } catch {}
    if (old === content) continue;
    if (check) stale.push(rel);
    else {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, content);
      console.log(`wrote native/src/theme/${rel}`);
    }
  }
  if (stale.length) {
    console.error(`native theme: stale ${stale.join(', ')}: run npm run theme:native`);
    return 1;
  }
  return 0;
}

if (process.argv[1] && import.meta.filename === process.argv[1]) process.exit(main(process.argv.slice(2)));
