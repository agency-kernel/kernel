// The console reads the shared tokens as web and native do (ds-console-shared): the rule of tokens.test.ts, "no
// reference token, no raw colour", over every console file, with no file left out. Its style sheets are held to it too:
// they name each colour by its token.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const SPIKE = join(import.meta.dirname, '..', '..');
const CONSOLE = join(SPIKE, 'console', 'src');

function files(p: string): string[] {
  if (statSync(p).isFile()) return [p];
  return readdirSync(p)
    .flatMap((n) => (['node_modules', 'dist', 'out'].includes(n) ? [] : files(join(p, n))))
    .filter((f) => ['.css', '.tsx', '.ts'].some((e) => f.endsWith(e)));
}

/** What a console file writes instead of a token: a reference token, or a colour of its own. */
export function rawIn(rel: string, source: string): string[] {
  const text = source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  const bad: string[] = [];
  if (/--ref-|['"`]ref\./.test(text)) bad.push(`${rel}: reads a reference token`);
  const colour = rel.endsWith('.css') ? /#[0-9a-fA-F]{3,8}\b|\b(rgb|rgba|hsl|hsla|oklch)\(/g : /['"`]#[0-9a-fA-F]{3,8}['"`]|\b(rgb|rgba|hsl|hsla|oklch)\(/g;
  for (const m of text.matchAll(colour)) bad.push(`${rel}: raw colour ${m[0]}`);
  return bad;
}

test('the console reads system and component tokens only: no reference token, no raw colour, no file left out', () => {
  const all = files(CONSOLE);
  assert.ok(all.some((f) => f.endsWith('styles.css')) && all.some((f) => f.endsWith('theme.tsx')), 'THE SCAN READS THE CONSOLE');
  const bad = all.flatMap((f) => rawIn(f.slice(SPIKE.length + 1), readFileSync(f, 'utf8')));
  assert.deepEqual(bad, [], 'THE CONSOLE WRITES A COLOUR OR A REFERENCE TOKEN OF ITS OWN');
});

test('what the console scan finds: a colour written out or a reference token; not a token, nor a colour in a comment', () => {
  assert.deepEqual(rawIn('a.tsx', "const c = '#000000';").length, 1);
  assert.deepEqual(rawIn('a.ts', "keys.filter((k) => k.startsWith('ref.'))").length, 1);
  assert.deepEqual(rawIn('a.css', '.a { color: #fff; background: rgba(0, 0, 0, .5) }').length, 2);
  assert.deepEqual(rawIn('a.css', '.a { color: var(--ref-color-neutral-900) }').length, 1);
  assert.deepEqual(rawIn('a.css', '.a { color: var(--color-text-default) } /* #fff */').length, 0);
  assert.deepEqual(rawIn('a.tsx', "// was '#000000'\nconst c = tokens['color.brand.primary'];").length, 0);
});
