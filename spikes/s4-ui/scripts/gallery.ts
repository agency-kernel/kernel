// `npm run gallery`: writes the gallery (test/gallery.ts) as a tenant in each look, builds the web app over it and
// serves one page that shows both looks, light and dark, side by side: http://localhost:47320. Made-up rows only.
import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join, normalize } from 'node:path';
import { stringify } from 'yaml';
import { GALLERY, galleryAnswer, galleryFiles, LOOKS, NOW, PAGES } from '../test/gallery.ts';

const SPIKE = new URL('..', import.meta.url).pathname;
const OUT = join(SPIKE, 'out', 'gallery');
const PORT = Number(process.env.GALLERY_PORT ?? 47320);
const color = process.argv.find((a) => /^#[0-9a-f]{6}$/i.test(a));
rmSync(OUT, { recursive: true, force: true });
for (const look of LOOKS) {
  const dir = join(OUT, 'tenants', look, GALLERY);
  mkdirSync(dir, { recursive: true });
  cpSync(join(SPIKE, 'fixtures', 'tenants', GALLERY), dir, { recursive: true });
  const f = galleryFiles(look, color);
  const files = { 'tenant.yaml': f.tenant, 'navigation.yaml': f.navigation, 'cedar.yaml': f.cedar, 'theme.overlay.yaml': f.theme };
  for (const [name, body] of Object.entries(files)) writeFileSync(join(dir, name), stringify(body));
  for (const id of PAGES) writeFileSync(join(dir, 'pages', `${id.slice(5)}.yaml`), stringify(f.pages[id]));
  const run = (args: string[], env = {}) => execFileSync('npx', args, { cwd: SPIKE, stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env, ...env } });
  run(['tsx', 'compiler/src/cli.ts', '--tenants', join(OUT, 'tenants', look), '--out', join(OUT, 'public', look)]);
  run(['vite', 'build', '-c', 'web/vite.config.ts', '--base', './'], { S4_PUBLIC_DIR: join(OUT, 'public', look), S4_OUT_DIR: join(OUT, 'web', look) });
}
const frame = (look: string, scheme: string) => `<figure><figcaption>${look}, ${scheme}</figcaption><iframe title="${look}, ${scheme}" data-src="/${look}/?tenant=${GALLERY}&roles=manager&client=web-1&locale=en&scheme=${scheme}"></iframe></figure>`;
const index = `<!doctype html><meta charset="utf-8"><title>Gallery</title><style>body{font:1rem system-ui;margin:1rem}main{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,26rem),1fr));gap:1rem}figure{margin:0}iframe{width:100%;height:80vh;border:1px solid}</style>
<p>${PAGES.map((p) => `<button data-page="${p}">${p.slice(5)}</button>`).join(' ')}</p><main>${LOOKS.flatMap((l) => ['light', 'dark'].map((s) => frame(l, s))).join('')}</main>
<script>const show=(p)=>document.querySelectorAll('iframe').forEach((f)=>{f.src='about:blank';setTimeout(()=>f.src=f.dataset.src+'#/'+p)});document.querySelectorAll('button').forEach((b)=>b.onclick=()=>show(b.dataset.page));show('${PAGES[0]}')</script>`;
const TYPE: Record<string, string> = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.png': 'image/png' };
// the rows' sessions are of one week: the pages' clock starts in it, as the tests' does
const clock = `<script>{const D=Date,by=${Date.parse(NOW)}-D.now();globalThis.Date=class extends D{constructor(...a){a.length?super(...a):super(D.now()+by)}static now(){return D.now()+by}}}</script>`;
createServer((req, res) => {
  const u = new URL(req.url ?? '/', `http://localhost:${PORT}`);
  const send = (status: number, type: string, body: string | Buffer) => (res.writeHead(status, { 'content-type': type }), res.end(body));
  if (u.pathname === '/') return send(200, 'text/html', index);
  if (u.pathname.startsWith('/v1/')) {
    const a = galleryAnswer(req.method ?? 'GET', u.href);
    return send(a.status, 'application/json', JSON.stringify(a.body));
  }
  const file = join(OUT, 'web', normalize(decodeURIComponent(u.pathname)).replace(/\/$/, '/index.html'));
  if (!statSync(file, { throwIfNoEntry: false })?.isFile()) return send(404, 'text/plain', 'not found');
  const body = readFileSync(file);
  return send(200, TYPE[extname(file)] ?? 'application/octet-stream', extname(file) === '.html' ? body.toString().replace('<head>', `<head>${clock}`) : body);
}).listen(PORT, '127.0.0.1', () => console.log(`gallery: http://localhost:${PORT}`));
