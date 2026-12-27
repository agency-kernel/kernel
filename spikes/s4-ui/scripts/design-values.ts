// Counts what a page or a block writes by hand instead of reading a token (docs/design-system.md): colours in the
// console (web and native have none: test/unit/tokens.test.ts), and text sizes, spacing and corners in web, native and
// console. `test/design-values.json` holds each file's count, a ceiling that only goes down: a file above it fails, a
// file not listed may hold none, and a file well under it must lower its line. After removing some:
//   npx tsx scripts/design-values.ts --write
// It reads text, not a program, so some pass by: a fallback in `var(--x, 6px)`, a number kept in a constant first, `vw`
// and `ch`, a colour's name chosen by a condition. And a text that looks like one counts: "#123".
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';

const SPIKE = join(import.meta.dirname, '..');
export const CEILINGS = join(SPIKE, 'test', 'design-values.json');
export type Counts = { colours: number; sizes: number };

/** A link to a place on the page (`href="#add"`) or in a drawing (`url(#fade)`) is no colour. */
const COLOUR = /(?<!href=\{?["'])(?<!url\(["']?)#[0-9a-fA-F]{3,8}\b|\b(?:rgb|rgba|hsl|hsla|hwb|lab|lch|oklch|oklab|color-mix)\(/g;
/** A colour by its name (CSS Color 4), as the value of a property that takes one. */
const NAMES = `
  aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood
  cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod
  darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon
  darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray
  dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green
  greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon
  lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon
  lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta
  maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen
  mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive
  olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru
  pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen
  seashell sienna silver skyblue slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato
  turquoise violet wheat white whitesmoke yellow yellowgreen
`;
const NAMED = new RegExp(`(?<![\\w-])(?:${NAMES.trim().split(/\s+/).join('|')})(?![\\w(-])`, 'gi');
const CSS_COLOURED = /(?:^|[;{\s])(?:--[\w-]+|(?:[a-z-]+-)?color|background|border(?:-[a-z]+)*|outline|fill|stroke|(?:box|text)-shadow|text-decoration)\s*:\s*([^;}]+)/g;
const TSX_COLOURED = /\b(?:color|background|border|outline|fill|stroke|\w+Color|\w+Shadow)\s*[:=]\s*\{?\s*(["'`][^"'`\n]*["'`])/g;
/** A comment, or a string, which is kept: `'image/*'` opens no comment. */
const COMMENT = /("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')|\/\*[\s\S]*?\*\//g;
const CSS_SIZE = /(?:^|[;{\s])(?:font|font-size|(?:row-|column-|grid-)?gap|(?:padding|margin)(?:-(?:block|inline|top|right|bottom|left)(?:-(?:start|end))?)?|border(?:-(?:top|bottom|start|end)-(?:left|right|start|end))?-radius)\s*:\s*([^;}]+)/g;
const TSX_SIZE = /\b(?:fontSize|gap|rowGap|columnGap|(?:padding|margin)(?:Top|Right|Bottom|Left|Start|End|Horizontal|Vertical|Block|Inline)?|border(?:Top|Bottom)?(?:Left|Right|Start|End)?Radius)\s*(?::|=\{)\s*([^,}\n]+)/g;
/** A length written out: a number other than 0, outside a `var()` and not a share of its box. */
const written = (v: string) => /(?:^|[^\w.%-])-?(?:\d*\.)?\d*[1-9]\d*(?:px|rem|em)?(?![\w%.])/.test(` ${v.replace(/var\([^)]*\)|\bth?\.space\([^)]*\)|\bparseFloat\([^)]*\)/g, '')}`);

export function count(path: string, text: string): Counts {
  const body = text.replace(COMMENT, '$1').replace(/^\s*\/\/.*$/gm, '');
  const css = path.endsWith('.css');
  const sizes = [...body.matchAll(css ? CSS_SIZE : TSX_SIZE)].filter((m) => written(m[1])).length;
  if (!path.startsWith('console/')) return { colours: 0, sizes };
  const named = [...body.matchAll(css ? CSS_COLOURED : TSX_COLOURED)].flatMap((m) => m[1].replace(/var\([^)]*\)|url\([^)]*\)/g, '').match(NAMED) ?? []);
  return { colours: [...body.matchAll(COLOUR)].length + named.length, sizes };
}

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) return ['node_modules', 'generated'].includes(n) || p.endsWith(join('native', 'src', 'theme')) ? [] : files(p);
    return /\.(css|tsx?)$/.test(n) && !/\.test\.tsx?$/.test(n) ? [p] : [];
  });
}

/** Every file that writes some by hand, with its counts. */
export function counts(): Record<string, Counts> {
  const all = ['web/src', 'native/src', 'console/src'].flatMap((d) => files(join(SPIKE, d))).sort();
  const rows = all.map((p) => [relative(SPIKE, p), count(relative(SPIKE, p), readFileSync(p, 'utf8'))] as const);
  return Object.fromEntries(rows.filter(([, c]) => c.colours + c.sizes > 0));
}

/** How far under its line a file may be before the line must follow: two lanes tidying one file do not collide. */
export const SLACK = 5;
export function problems(now: Record<string, Counts>, ceilings: Record<string, Counts>): string[] {
  const out: string[] = [];
  for (const f of new Set([...Object.keys(now), ...Object.keys(ceilings)]))
    for (const k of ['colours', 'sizes'] as const) {
      const [n, max] = [now[f]?.[k] ?? 0, ceilings[f]?.[k] ?? 0];
      if (n > max) out.push(`${f}: ${n} hand-written ${k}, at most ${max}: use a token (docs/design-system.md)`);
      if (n < max - SLACK) out.push(`${f}: ${n} hand-written ${k}, its line still says ${max}: run npx tsx scripts/design-values.ts --write`);
    }
  return out;
}

if (process.argv[1] === import.meta.filename) {
  const now = counts();
  const old: Record<string, Counts> = JSON.parse(readFileSync(CEILINGS, 'utf8'));
  // never up: a file above its line keeps the line, and the test keeps failing
  const low = (f: string, k: keyof Counts) => (Object.keys(old).length ? Math.min(now[f][k], old[f]?.[k] ?? 0) : now[f][k]);
  if (process.argv.includes('--write'))
    writeFileSync(CEILINGS, `{\n${Object.keys(now).filter((f) => low(f, 'colours') + low(f, 'sizes') > 0).map((f) => `  ${JSON.stringify(f)}: { "colours": ${low(f, 'colours')}, "sizes": ${low(f, 'sizes')} }`).join(',\n')}\n}\n`);
  const sum = (k: keyof Counts) => Object.values(now).reduce((s, c) => s + c[k], 0);
  console.log(`${sum('colours')} colours and ${sum('sizes')} sizes written by hand in ${Object.keys(now).length} files`);
}
