// Build every screen document of every tenant into out/public (served to the renderers as the "server" answer),
// plus theme files, mock data and stats. The tenants are the fixtures' unless `--tenants <dir>` names another
// directory (one folder per tenant, as in fixtures/tenants): a private pack keeps its agencies' UI config, and their
// wording, in its own repository and builds the app from there.
//
// `--product --tenant <name> --out <dir>` builds what the product app serves (`npm run build:app`): ONE tenant per
// output directory (no other agency is listed or reachable from it), on the records API only (its data comes from
// /v1 under the reader's token), and nothing the spike's tests need: no rows, no mock Cedar answers, no tenant index,
// no tampered test documents, no stats.
import { existsSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { BLOCK_PROPS, HOME_ROUTE, SIZE_CLASSES } from '@s4/schema';
import { buildBundle, compileScreen, countBlocks, docSize, splitTexts, walkDoc } from './compile.ts';
import { type Reachable } from './reachable.ts';
import { guestStrings } from './guest.ts';
import { DEFAULT_PACK_ROOTS, FIXTURES, listTenants, loadCore, loadTenant, packFile } from './load.ts';
import { BRAND_FONTS_CSS, brandFor, copyBrandFiles, fontFaceCss } from './brand.ts';
import { installFiles } from './install.ts';
import { copyPackMedia, mediaPacks } from './media.ts';
import { fontsOf, layersOf, lookOf } from './look.ts';
import { compileTheme, sizesOf } from './tokens.ts';
import { validateBundle } from './validate.ts';

const PRODUCT = process.argv.includes('--product');
const arg = (name: string) => {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
};
const TENANTS = resolve(arg('--tenants') ?? join(FIXTURES, 'tenants'));
// `--pack-root <dir>` (repeatable): more pack roots, searched after the kernel's packs (a private pack's theme for
// `theme_pack`); each is made absolute, and every file read from it goes through the loader's path guard.
const PACK_ROOTS = [...DEFAULT_PACK_ROOTS, ...process.argv.flatMap((a, i) => (a === '--pack-root' && process.argv[i + 1] ? [resolve(process.argv[i + 1])] : []))];
const OUT = resolve(arg('--out') ?? join(FIXTURES, '..', 'out', 'public'));
const stop = (msg: string) => {
  console.error(msg);
  process.exit(2);
};
if (!existsSync(TENANTS)) stop(`--tenants: no directory ${TENANTS}`);
for (const r of PACK_ROOTS) if (!existsSync(r)) stop(`--pack-root: no directory ${r}`);
const ONLY = arg('--tenant');
if (PRODUCT && (!ONLY || !arg('--out'))) stop('--product builds one tenant: give --tenant <name> and --out <dir>');
if (ONLY && !listTenants(TENANTS).includes(ONLY)) stop(`--tenant: no tenant ${ONLY} in ${TENANTS}`);
const write = (p: string, v: unknown) => {
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, JSON.stringify(v));
};

// The output directory is emptied first: only one under the spike's out/ (a build's own), so a mistaken --out never
// wipes another folder.
const OUT_ROOT = resolve(join(FIXTURES, '..', 'out'));
if (OUT !== OUT_ROOT && !OUT.startsWith(`${OUT_ROOT}/`)) stop(`--out: ${OUT} is not under ${OUT_ROOT}`);
rmSync(OUT, { recursive: true, force: true });
const core = loadCore();
const stats: any = { tenants: {}, docs: 0, compile_ms_total: 0, max_gz: { bytes: 0, doc: '' }, max_blocks: 0 };
const rows: any[] = [];
let failed = false;
// pack media already copied in this build, and which pack wrote each asset path
const mediaDone = new Set<string>();
const mediaTaken = new Map<string, string>();

for (const name of ONLY ? [ONLY] : listTenants(TENANTS)) {
  const files = loadTenant(name, join(TENANTS, name), PACK_ROOTS);
  if (PRODUCT && files.tenant.api !== 'records') stop(`--product: ${name} does not read the records API (api: records)`);
  const t0 = performance.now();
  const { bundle, errors } = buildBundle(core, files);
  const errs = [...errors, ...validateBundle(bundle)];
  const validateMs = performance.now() - t0;
  if (errs.length) {
    failed = true;
    console.error(`${name}: ${errs.length} validation errors`, errs.slice(0, 10));
    continue;
  }
  // every page, every declared route, and the home route a renderer asks for when the address names none
  const routes = [...new Set([...Object.keys(bundle.pages), ...Object.keys(files.screens.routes ?? {}), HOME_ROUTE])];
  const ts: any = { validate_ms: +validateMs.toFixed(1), docs: 0, compile_ms: 0, gz: [] as number[], bytes: [] as number[], fallbacks: 0 };
  // G-PCW-58: each locale's fixed runtime texts, written once (texts/<tenant>/<locale>-<hash>.json), not in every document
  const textsOf = new Map<string, { ref: string; text: string }>();
  const reachable: Reachable = new Map();
  for (const roles of files.tenant.role_sets) {
    for (const client of core.clients) {
      for (const locale of files.tenant.locales) {
        for (const route of routes) {
          for (const size of SIZE_CLASSES) {
            const s = performance.now();
            const { doc: whole } = compileScreen(bundle, { roles, size, client, locale, route }, { reachable });
            const ms = performance.now() - s;
            const key = [...roles].sort().join('+');
            let doc = whole;
            if (whole.kind === 'screen') {
              const split = splitTexts(whole);
              const text = JSON.stringify(split.texts);
              // one file per locale holds only if every document of it carries the same texts: a build stops otherwise
              if ((textsOf.get(locale)?.text ?? text) !== text) stop(`${name}: ${client.id}/${locale}/${key}/${route}/${size} carries other runtime texts than the rest of ${locale}`);
              textsOf.set(locale, { ref: split.doc.texts!, text });
              doc = split.doc;
            }
            write(join(OUT, 'docs', name, client.id, locale, key, route, `${size}.json`), doc);
            ts.docs++;
            ts.compile_ms += ms;
            if (doc.kind === 'screen') {
              const sz = docSize(doc);
              ts.gz.push(sz.gz);
              ts.bytes.push(sz.bytes);
              ts.fallbacks += doc.fallbacks.length;
              const blocks = countBlocks(doc.root);
              stats.max_blocks = Math.max(stats.max_blocks, blocks);
              if (sz.gz > stats.max_gz.bytes) stats.max_gz = { bytes: sz.gz, raw: sz.bytes, doc: `${name}/${client.id}/${locale}/${key}/${route}/${size}` };
              rows.push({ tenant: name, client: client.id, locale, roles: key, route, size, gz: sz.gz, bytes: sz.bytes, blocks, ms: +ms.toFixed(3) });
              // renderer safety-net fixture: a server newer than the client sends a block this build never heard of
              if (client.id === 'web-1' && !PRODUCT) {
                const tampered = structuredClone(doc);
                let done = false;
                walkDoc(tampered.root, (n) => {
                  if (!done && n.type === 'block') {
                    n.block = 'gizmo@9';
                    done = true;
                  }
                });
                tampered.key.client = 'web-1-unknown-block';
                write(join(OUT, 'docs', name, 'web-1-unknown-block', locale, key, route, `${size}.json`), tampered);
              }
            }
          }
        }
      }
    }
  }
  for (const { ref, text } of textsOf.values()) write(join(OUT, 'texts', name, `${ref}.json`), JSON.parse(text));
  for (const scheme of Object.keys(core.resolver.modifiers.scheme))
    for (const density of Object.keys(core.resolver.modifiers.density))
      write(join(OUT, 'theme', name, `${scheme}-${density}.json`), compileTheme(core.tokens, core.resolver, files.theme, scheme, density, files.packTheme));
  // a size class the theme sets values for has its own file: `<scheme>-<density>-<size>.json` (G-THEME-28)
  const drawn = layersOf(core.resolver, files.theme, files.packTheme);
  for (const size of sizesOf(drawn.overlay, drawn.pack))
    for (const scheme of Object.keys(core.resolver.modifiers.scheme))
      for (const density of Object.keys(core.resolver.modifiers.density))
        write(join(OUT, 'theme', name, `${scheme}-${density}-${size}.json`), compileTheme(core.tokens, core.resolver, files.theme, scheme, density, files.packTheme, size));
  // the pack the look comes from, and the look drawn: the server draws an agency's own colours over its own pack's only
  // (crates/server/src/look.rs)
  write(join(OUT, 'theme', name, 'pack.json'), { pack: files.themePack?.id ?? files.pack?.id ?? null, look: lookOf(files.theme, files.packTheme) });
  // the brand's files (logo, favicon, fonts) next to the theme, and what the shell reads per scheme
  const refused = copyBrandFiles(files.theme?.assets, join(TENANTS, name), join(OUT, 'brand', name));
  if (refused.length) stop(`${name}: brand assets refused: ${refused.join('; ')}`);
  // the packs' media files (`<pack>/media/`) under assets/, where `asset:<path>` rows load from (G-PCB-9): the
  // blueprint pack's, then the theme pack's (G-PCB-12); each pack once, through the pack path guard, and a path two
  // packs ship is refused rather than overwritten
  for (const p of mediaPacks(files)) {
    if (mediaDone.has(p.id)) continue;
    mediaDone.add(p.id);
    const dir = packFile(p.root, p.id, 'media');
    const media = dir ? copyPackMedia(p.id, dir, OUT, mediaTaken) : { copied: [], refused: [] };
    if (media.refused.length) stop(`${name}: pack ${p.id} media refused: ${media.refused.join('; ')}`);
  }
  // the look's own font (ds-foundations), behind the agency's own: next to the brand's files, linked like them, with the
  // font's licence beside it (docs/licences.md, "Vendored fonts")
  const lookFonts = fontsOf(core.resolver, files.theme, files.packTheme);
  const noFont = copyBrandFiles({ fonts: [...lookFonts, ...lookFonts.map((f) => ({ ...f, src: f.licence }))] }, join(FIXTURES, 'core', 'fonts'), join(OUT, 'brand', name));
  if (noFont.length) stop(`${name}: look fonts refused: ${noFont.join('; ')}`);
  const assets = lookFonts.length ? { ...files.theme?.assets, fonts: [...(files.theme?.assets?.fonts ?? []), ...lookFonts] } : files.theme?.assets;
  const fontsCss = `theme/${name}/${BRAND_FONTS_CSS}`;
  write(join(OUT, 'theme', name, 'brand.json'), Object.fromEntries(Object.keys(core.resolver.modifiers.scheme).map((s) => [s, brandFor(assets, s, `brand/${name}/`, fontsCss)])));
  // the guest's join page (row k-call-guests part 4): the agency's languages and the call's words, beside its look
  write(join(OUT, 'theme', name, 'guest.json'), guestStrings(bundle));
  // the fonts' stylesheet: its URLs are relative to the file, two folders under the app
  const fonts = brandFor(assets, 'light', `../../brand/${name}/`).fonts;
  if (fonts.length) writeFileSync(join(OUT, fontsCss), `${fontFaceCss(fonts)}\n`);
  // f-phone-app: the tenant's web app manifest and icons, from its name, light theme and brand (compiler/src/install.ts)
  const light = brandFor(files.theme?.assets, 'light', `brand/${name}/`);
  for (const [file, body] of Object.entries(installFiles({ tenant: name, name: files.tenant.name, theme: compileTheme(core.tokens, core.resolver, files.theme, 'light', 'comfortable', files.packTheme), brandIcon: light.logo.icon ?? light.logo.mark ?? light.favicon })))
    writeFileSync(join(OUT, 'theme', name, file), body);
  // The product app reads every row from /v1 and leaves access to the server: no rows, no mock Cedar answers.
  write(
    join(OUT, 'data', `${name}.json`),
    PRODUCT
      ? { tenant: name, kernel_tenant: files.tenant.kernel_tenant, commands: files.tenant.commands, api: 'records', queries: files.tenant.queries }
      : { tenant: name, kernel_tenant: files.tenant.kernel_tenant, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries },
  );
  const sorted = (a: number[]) => [...a].sort((x, y) => x - y);
  const pct = (a: number[], p: number) => sorted(a)[Math.min(a.length - 1, Math.floor(a.length * p))];
  stats.tenants[name] = {
    validate_ms: ts.validate_ms,
    docs: ts.docs,
    compile_ms_total: +ts.compile_ms.toFixed(1),
    compile_ms_avg: +(ts.compile_ms / ts.docs).toFixed(3),
    gz_p50: pct(ts.gz, 0.5),
    gz_max: Math.max(...ts.gz),
    raw_p50: pct(ts.bytes, 0.5),
    raw_max: Math.max(...ts.bytes),
    fallbacks: ts.fallbacks,
  };
  stats.docs += ts.docs;
  stats.compile_ms_total += ts.compile_ms;
}
stats.compile_ms_total = +stats.compile_ms_total.toFixed(1);
write(join(OUT, 'clients.json'), core.clients);
if (PRODUCT) {
  if (failed) process.exit(1);
  console.log(`${stats.docs} documents of ${ONLY} in ${OUT}`);
  process.exit(0);
}
// prop names each core block accepts (the fallback e2e test checks that a sent block carries only its own)
write(join(OUT, 'blocks.json'), Object.fromEntries(Object.entries(BLOCK_PROPS).map(([k, v]) => [k, Object.keys((v as any).shape)])));
write(join(OUT, 'index.json'), { tenants: listTenants(TENANTS), clients: core.clients.map((c) => c.id) });
writeFileSync(join(OUT, '..', 'stats.json'), JSON.stringify(stats, null, 2));
writeFileSync(join(OUT, '..', 'docs.tsv'), ['tenant\tclient\tlocale\troles\troute\tsize\tgz\tbytes\tblocks\tms', ...rows.map((r) => Object.values(r).join('\t'))].join('\n'));
console.log(JSON.stringify(stats, null, 2));
if (failed) process.exit(1);
