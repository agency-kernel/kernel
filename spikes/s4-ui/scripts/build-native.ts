// The usager app of ONE tenant as the server serves it under /app/native/ (crates/server/src/ui.rs, AP_NATIVE_DIR):
// the Expo web export of native/ (Expo Router, native/app/**; Metro, as on a device) and the tenant's screen documents,
// theme and query declarations compiled in product mode (as `npm run build:app`: no rows, no mock access answers, no
// other tenant), in out/native/<tenant>. The export's base URL is native/app.json `experiments.baseUrl`, which must be
// the server's mount (ui::NATIVE); this script refuses any other.
//
//   npm run build:native -- --tenant oakridge-tutoring
//   npm run build:native -- --tenants ../pack/ui/tenants --tenant <agency>
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const MOUNT = '/app/native';
const root = fileURLToPath(new URL('..', import.meta.url));
const args = process.argv.slice(2);
const at = args.indexOf('--tenant');
const tenant = at >= 0 ? args[at + 1] : undefined;
if (!tenant || !/^[a-z0-9][a-z0-9_-]*$/.test(tenant)) {
  console.error('build:native builds one tenant: npm run build:native -- [--tenants <dir>] --tenant <name>');
  process.exit(2);
}
const base = JSON.parse(readFileSync(`${root}native/app.json`, 'utf8')).expo?.experiments?.baseUrl;
if (base !== MOUNT) {
  console.error(`native/app.json experiments.baseUrl is ${JSON.stringify(base)}: the server mounts the usager app at ${MOUNT}`);
  process.exit(2);
}
// the page links react-native-web's sheet under the base URL (native/public/index.html)
if (!readFileSync(`${root}native/public/index.html`, 'utf8').includes(`href="${MOUNT}/rnw.css"`)) {
  console.error(`native/public/index.html does not link ${MOUNT}/rnw.css`);
  process.exit(2);
}
const publicDir = `${root}out/native-public/${tenant}`;
const outDir = `${root}out/native/${tenant}`;
const run = (cmd: string, a: string[], cwd = root) => {
  const r = spawnSync(cmd, a, { cwd, stdio: 'inherit', env: process.env });
  if (r.status !== 0) process.exit(r.status ?? 1);
};
run('npx', ['tsx', 'compiler/src/cli.ts', '--product', '--out', publicDir, ...args]);
rmSync(outDir, { recursive: true, force: true });
run('npx', ['expo', 'export', '--platform', 'web', '--output-dir', outDir, '--clear'], `${root}native`);
// the documents beside the bundle: the app reads them under its base URL
cpSync(publicDir, outDir, { recursive: true });
if (!existsSync(`${outDir}/index.html`) || !existsSync(`${outDir}/clients.json`)) {
  console.error(`build:native: ${outDir} has no index.html or clients.json`);
  process.exit(1);
}
console.log(`\nusager app of ${tenant} built: serve it with AP_NATIVE_DIR=${outDir}`);
