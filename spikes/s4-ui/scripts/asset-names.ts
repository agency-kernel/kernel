// Guard GO5: a built asset name is never reused with different content (content-hashed names cached for a year
// must change when their bytes do). Builds the web renderer twice, the second time with a change in a source
// module, and fails if any file name present in both builds has different bytes. `index.html` (never long-cached)
// and files copied from the public dir (screen documents, served without long caching) are not content-named.
// The same is done on a small fixture with a lazily loaded module (scripts/go5-fixture), changing a leaf of the lazy
// graph. Usage: npm run check:assets (four builds, a few seconds each)
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, statSync, writeFileSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join, relative } from 'node:path';
import { tmpdir } from 'node:os';

const SPIKE = join(import.meta.dirname, '..');

function listFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? listFiles(p) : [p];
  });
}

const sha = (p: string) => createHash('sha256').update(readFileSync(p)).digest('hex');

/** Names present in both builds with different bytes (excluding `ignore`, paths relative to the build root). */
export function reusedNames(a: string, b: string, ignore: (rel: string) => boolean): string[] {
  const inA = new Map(listFiles(a).map((p) => [relative(a, p), sha(p)]));
  const out: string[] = [];
  for (const p of listFiles(b)) {
    const rel = relative(b, p);
    if (ignore(rel)) continue;
    const h = inA.get(rel);
    if (h !== undefined && h !== sha(p)) out.push(rel);
  }
  return out.sort();
}

function build(args: string[], outDir: string) {
  execFileSync('npx', ['vite', 'build', ...args, '--outDir', outDir, '--emptyOutDir', '--logLevel', 'error'], {
    cwd: SPIKE,
    stdio: 'inherit',
  });
}

/** Builds twice with `probe` changed in between; returns the reused names and the count of new names. */
function twoBuilds(args: string[], probe: string, ignore: (rel: string) => boolean) {
  const tmp = mkdtempSync(join(tmpdir(), 'asset-names-'));
  const [a, b] = [join(tmp, 'a'), join(tmp, 'b')];
  const original = readFileSync(probe, 'utf8');
  build(args, a);
  try {
    writeFileSync(probe, `${original}\n;(globalThis as any).__assetProbe = ${Date.now()};\n`);
    build(args, b);
  } finally {
    writeFileSync(probe, original);
  }
  const fresh = listFiles(b).filter((p) => !existsSync(join(a, relative(b, p)))).length;
  return { reused: reusedNames(a, b, ignore), fresh };
}

function main() {
  const pub = join(SPIKE, 'out', 'public');
  const fromPublic = new Set(existsSync(pub) ? listFiles(pub).map((p) => relative(pub, p)) : []);
  const web = twoBuilds(['-c', 'web/vite.config.ts'], join(SPIKE, 'web', 'src', 'main.tsx'), (rel) => {
    return rel === 'index.html' || fromPublic.has(rel);
  });
  // A change deep in a lazily loaded graph: the case where an importer's chunk can keep its name with new bytes.
  const fixture = join(SPIKE, 'scripts', 'go5-fixture');
  const lazy = twoBuilds(['scripts/go5-fixture'], join(fixture, 'shared.ts'), (rel) => rel === 'index.html');
  const runs = [
    { name: 'web', ...web },
    { name: 'lazy fixture', ...lazy },
  ];
  let failed = false;
  for (const r of runs) {
    const problems = [
      ...(r.fresh === 0 ? ['the probe change produced no new asset name: is the build content-hashed?'] : []),
      ...(r.reused.length ? [`asset names reused with different content:\n  ${r.reused.join('\n  ')}`] : []),
    ];
    for (const p of problems) console.error(`GO5 ${r.name}: ${p}`);
    failed ||= problems.length > 0;
    if (!problems.length) console.log(`GO5 ${r.name}: ok (${r.fresh} new content-named file(s), no name reused)`);
  }
  if (failed) process.exit(1);
}

if (process.argv[1] && import.meta.filename === process.argv[1]) main();
