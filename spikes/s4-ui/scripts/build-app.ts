// The product web app of ONE tenant: compiles its screen documents in product mode (compiler/src/cli.ts
// `--product`: no rows, no mock Cedar answers, no tenant index, no test documents) from the fixtures' tenants or from
// `--tenants <dir>` (a private pack's UI config), then builds the web renderer with them into out/app/<tenant>. The
// tenant's pack ships its images and videos in `<pack>/media/`: they are copied to the app's `assets/`, where rows
// addressed `asset:<path>` load from (compiler/src/media.ts; media types only, the build stops on a refused file). The
// server serves that directory under /app/ when AP_UI_DIR names it (crates/server/src/ui.rs). One tenant per build
// and per directory: no other agency is listed in it or reachable from it.
//
//   npm run build:app -- --tenant oakridge-tutoring
//   npm run build:app -- --tenants ../pack/ui/tenants --tenant <agency>
//   npm run build:app -- --tenants ../pack/ui/tenants --pack-root ../pack/packs --tenant <agency>   # theme_pack there
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const args = process.argv.slice(2);
const at = args.indexOf('--tenant');
const tenant = at >= 0 ? args[at + 1] : undefined;
if (!tenant || !/^[a-z0-9][a-z0-9_-]*$/.test(tenant)) {
  console.error('build:app builds one tenant: npm run build:app -- [--tenants <dir>] [--pack-root <dir>]... --tenant <name>');
  process.exit(2);
}
const publicDir = `${root}out/app-public/${tenant}`;
const outDir = `${root}out/app/${tenant}`;
const run = (cmd: string, a: string[], env: Record<string, string> = {}) => {
  const r = spawnSync(cmd, a, { cwd: root, stdio: 'inherit', env: { ...process.env, ...env } });
  if (r.status !== 0) process.exit(r.status ?? 1);
};
run('npx', ['tsx', 'compiler/src/cli.ts', '--product', '--out', publicDir, ...args]);
run('npx', ['vite', 'build', '-c', 'web/vite.config.ts'], { S4_PUBLIC_DIR: publicDir, S4_OUT_DIR: outDir });
console.log(`\napp of ${tenant} built: serve it with AP_UI_DIR=${outDir}`);
