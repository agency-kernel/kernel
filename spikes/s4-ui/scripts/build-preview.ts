// The tenant preview (UI conception 6.2): every page of every tenant, per role set and size class, light and dark
// side by side, as screenshots of the built app with fixture data, and a static index to review them. No server: the
// built web app is served locally, mock tenants read their fixture data, records tenants a records API answered from
// `fixtures/tenants/<tenant>/preview.yaml` (scripts/preview/records-stub.ts).
//
//   npm run compile && npm run build:web && npm run build:preview [-- --tenant <name>] [--sizes compact,large]
//
// Writes out/preview/index.html, out/preview/manifest.json and out/preview/<tenant>/*.png.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { chromium } from '@playwright/test';
import { parse } from 'yaml';
import { stubRecords, type PreviewData } from './preview/records-stub.ts';

const SPIKE = join(import.meta.dirname, '..');
const PUBLIC = join(SPIKE, 'out', 'public');
const OUT = join(SPIKE, 'out', 'preview');
const PORT = 47311;
const BASE = `http://localhost:${PORT}`;
/** The viewport width of each size class (test/e2e/util.ts SIZE_OF). */
const WIDTH: Record<string, number> = { compact: 360, medium: 700, expanded: 1000, large: 1400, xlarge: 1800 };
const arg = (name: string) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
const SIZES = (arg('--sizes') ?? 'compact,large').split(',').filter((s) => s in WIDTH);
const SCHEMES = ['light', 'dark'] as const;
const CLIENT = 'web-1';
const LOCALE = 'en';

export type Shot = { tenant: string; roles: string; route: string; size: string; scheme: string; file: string; errors: string[] };

/** The pages the build made for a tenant: role set -> routes (from out/public/docs). */
function pagesOf(tenant: string): Record<string, string[]> {
  const dir = join(PUBLIC, 'docs', tenant, CLIENT, LOCALE);
  const out: Record<string, string[]> = {};
  if (!existsSync(dir)) return out;
  for (const roles of readdirSync(dir).sort()) out[roles] = readdirSync(join(dir, roles)).filter((r) => r !== 'page.home').sort();
  return out;
}

function previewData(tenant: string): PreviewData & { routes?: Record<string, PreviewData> } {
  const f = join(SPIKE, 'fixtures', 'tenants', tenant, 'preview.yaml');
  return existsSync(f) ? (parse(readFileSync(f, 'utf8')) ?? {}) : {};
}

async function serve(): Promise<() => void> {
  const p = spawn('npx', ['vite', 'preview', '-c', 'web/vite.config.ts', '--port', String(PORT), '--strictPort'], { cwd: SPIKE, stdio: 'ignore', detached: true });
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(`${BASE}/clients.json`)).ok) return () => process.kill(-p.pid!);
    } catch {
      /* not up yet */
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  process.kill(-p.pid!);
  throw new Error('the web preview server did not start');
}

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);

function index(shots: Shot[]): string {
  const tenants = [...new Set(shots.map((s) => s.tenant))];
  const body = tenants
    .map((t) => {
      const mine = shots.filter((s) => s.tenant === t);
      const keys = [...new Set(mine.map((s) => `${s.roles}|${s.route}`))];
      const rows = keys
        .map((k) => {
          const [roles, route] = k.split('|');
          const cells = SIZES.map((size) => {
            const pair = SCHEMES.map((scheme) => mine.find((s) => s.roles === roles && s.route === route && s.size === size && s.scheme === scheme)).filter(Boolean) as Shot[];
            return `<td>${pair.map((s) => `<figure><a href="${esc(s.file)}"><img loading="lazy" src="${esc(s.file)}" alt="${esc(`${route} ${roles} ${size} ${s.scheme}`)}" width="${Math.min(WIDTH[size], 420)}"></a><figcaption>${esc(`${size} · ${s.scheme}`)}${s.errors.length ? ` · <strong>${s.errors.length} error(s)</strong>` : ''}</figcaption></figure>`).join('')}</td>`;
          }).join('');
          return `<tr><th scope="row">${esc(route)}<br><small>${esc(roles)}</small></th>${cells}</tr>`;
        })
        .join('\n');
      return `<section><h2 id="${esc(t)}">${esc(t)}</h2><table><thead><tr><th>Page · role set</th>${SIZES.map((s) => `<th>${esc(s)} (${WIDTH[s]} px): light · dark</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table></section>`;
    })
    .join('\n');
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Tenant preview</title>
<style>body{font-family:system-ui,sans-serif;margin:16px;color:#101828;background:#fff}table{border-collapse:collapse}th,td{border:1px solid #d0d5dd;padding:8px;vertical-align:top;text-align:left}figure{display:inline-block;margin:0 8px 8px 0}img{border:1px solid #d0d5dd;display:block}figcaption{font-size:12px;color:#475467}</style>
</head><body><h1>Tenant preview</h1><p>Every page per role set and size class, light and dark, from the build's documents and fixture data (records tenants: <code>preview.yaml</code>). Generated ${esc(new Date().toISOString().slice(0, 10))}.</p><nav>${tenants.map((t) => `<a href="#${esc(t)}">${esc(t)}</a>`).join(' · ')}</nav>${body}</body></html>\n`;
}

async function main() {
  if (!existsSync(join(PUBLIC, 'index.json')) || !existsSync(join(SPIKE, 'out', 'web', 'index.html'))) throw new Error('build first: npm run compile && npm run build:web');
  const only = arg('--tenant');
  const tenants: string[] = JSON.parse(readFileSync(join(PUBLIC, 'index.json'), 'utf8')).tenants.filter((t: string) => !only || t === only);
  rmSync(OUT, { recursive: true, force: true });
  mkdirSync(OUT, { recursive: true });
  const stop = await serve();
  const browser = await chromium.launch(process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {});
  const shots: Shot[] = [];
  try {
    for (const tenant of tenants) {
      const data = previewData(tenant);
      mkdirSync(join(OUT, tenant), { recursive: true });
      for (const [roles, routes] of Object.entries(pagesOf(tenant)))
        for (const route of routes)
          for (const size of SIZES)
            for (const scheme of SCHEMES) {
              const page = await browser.newPage({ viewport: { width: WIDTH[size], height: 900 }, deviceScaleFactor: 1 });
              const errors: string[] = [];
              page.on('pageerror', (e) => errors.push(e.message));
              page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
              await stubRecords(page, data);
              const args = new URLSearchParams(data.routes?.[route]?.args ?? {}).toString();
              await page.goto(`${BASE}/?tenant=${tenant}&roles=${encodeURIComponent(roles)}&client=${CLIENT}&locale=${LOCALE}&scheme=${scheme}#/${route}${args ? `?${args}` : ''}`);
              await page.locator('.app[data-state="ready"]').waitFor({ timeout: 15_000 }).catch(() => errors.push('not ready in 15 s'));
              await page.waitForLoadState('networkidle').catch(() => {});
              const file = `${tenant}/${roles}--${route}--${size}--${scheme}.png`;
              await page.screenshot({ path: join(OUT, file), fullPage: true });
              shots.push({ tenant, roles, route, size, scheme, file, errors });
              await page.close();
            }
    }
  } finally {
    await browser.close();
    stop();
  }
  writeFileSync(join(OUT, 'manifest.json'), JSON.stringify({ sizes: SIZES, schemes: SCHEMES, shots }, null, 1) + '\n');
  writeFileSync(join(OUT, 'index.html'), index(shots));
  const bad = shots.filter((s) => s.errors.length);
  console.log(`preview: ${shots.length} screenshots, ${bad.length} with errors -> out/preview/index.html`);
  for (const s of bad.slice(0, 20)) console.log(`  ${s.file}: ${s.errors[0]}`);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
