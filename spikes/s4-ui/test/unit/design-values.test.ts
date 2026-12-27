// No new hand-written colour or size (ds-foundations): each file's count is a ceiling that only goes down
// (test/design-values.json, scripts/design-values.ts), and the console has the tokens to read instead.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { compileTheme } from '@s4/compiler';
import { consoleTokens } from '../../console/src/tokens.ts';
import { CEILINGS, count, counts, problems, SLACK } from '../../scripts/design-values.ts';
import { core } from './helpers.ts';

test('no page, block or console file writes more colours or sizes by hand than its line allows', () => {
  assert.deepEqual(problems(counts(), JSON.parse(readFileSync(CEILINGS, 'utf8'))), [], 'NO NEW HAND-WRITTEN COLOUR OR SIZE');
});

test('what counts: a colour in the console, a text size, spacing or corner with a number; not a token, a zero or a share', () => {
  const css = (t: string) => count('web/src/a.css', t).sizes;
  assert.equal(css('.a { padding: 4px; margin: 0 -2px; gap: .5rem; border-radius: calc(var(--radius-md) + 2px); font-size: 12px }'), 5);
  assert.equal(css('.a{padding-inline-start:1px;margin-top:10px;border-top-left-radius:3px;row-gap:2em}'), 4);
  assert.equal(css('.a { padding: 0; margin: 0 auto; gap: var(--space-2); border-radius: 50%; font-size: inherit; width: 4px } /* padding: 4px */'), 0);
  const tsx = (t: string) => count('native/src/a.tsx', t).sizes;
  assert.equal(tsx("{ gap: 8, paddingHorizontal: 10, borderRadius: on ? 4 : 0 }"), 3);
  assert.equal(tsx("{ gap: th.space(2), fontSize: th.font, padding: 0, borderRadius: '50%', width: 44 }"), 0);
  assert.equal(count('console/src/a.css', '.a { color: #fff; background: rgb(0 0 0 / 0.4) }').colours, 2);
  // a string that looks like a comment hides nothing; a shorthand and a JSX prop count; a link to a place does not
  assert.equal(tsx("const t = 'image/*'; const s = { padding: 12, gap: 8 }; /** a note */"), 2, 'A STRING HIDES NO SIZE');
  assert.equal(css('.a { font: 700 12px/16px serif; grid-gap: 4px } .b { font: var(--font-body) }'), 2);
  assert.equal(tsx('<Icon fontSize={12} />'), 1);
  const colours = (name: string, t: string) => count(`console/src/a.${name}`, t).colours;
  assert.equal(colours('tsx', '<a href="#add">Add</a><a href={"#add"}>Add</a><path fill="url(#fade)" />'), 0);
  assert.equal(colours('css', '.a { color: red; background:white; border: 1px solid navy; --ink: Teal; box-shadow: 0 1px 2px black }'), 5, 'A COLOUR BY ITS NAME COUNTS');
  assert.equal(colours('tsx', `<i style={{ color: 'red', borderColor: "tomato" }} fill="white" />`), 3, 'A COLOUR BY ITS NAME COUNTS');
  assert.equal(colours('css', '.red { white-space: nowrap; color: var(--red); background: url(white.png) } .tan:hover { color: inherit; background: transparent }'), 0);
  assert.equal(colours('tsx', `const t = 'a red one'; const o = { label: 'white', color: 'var(--red)' };`), 0);
});

test('a ceiling only goes down: above it fails, a file with no line may hold none, one well under it must lower its line', () => {
  const at = (sizes: number) => ({ 'web/src/a.css': { colours: 0, sizes } });
  assert.equal(problems(at(10), at(10)).length, 0);
  assert.equal(problems(at(11), at(10)).length, 1);
  assert.equal(problems(at(1), {}).length, 1, 'A NEW FILE WRITES NONE');
  assert.equal(problems(at(10 - SLACK), at(10)).length, 0);
  assert.equal(problems(at(10 - SLACK - 1), at(10)).length, 1, 'A CEILING FOLLOWS DOWN');
  assert.equal(problems({}, at(10)).length, 1, 'a file that is gone, or clean, leaves the list');
});

test('the console has the tokens the web app reads for the same theme', () => {
  const web = compileTheme(core.tokens, core.resolver, { look: 'modern' }, 'light', 'comfortable', undefined, 'expanded');
  assert.deepEqual(consoleTokens('expanded'), Object.fromEntries(Object.entries(web).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v])));
  assert.notEqual(consoleTokens('compact')['--font-size-title'], consoleTokens('expanded')['--font-size-title']);
});
