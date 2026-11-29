// Runs a command while holding a machine-wide lock, so two browser test runs never overlap: the Playwright config
// serves the built renderers on fixed ports, and scripts/mutate.sh runs two mutation entries at a time. The lock is a
// directory (mkdir is atomic on every platform); a lock older than LOCK_STALE_MS is taken over.
//
//   node test/e2e/serial.mjs npx playwright test -c test/playwright.config.ts ...
import { spawnSync } from 'node:child_process';
import { mkdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const LOCK = join(tmpdir(), 's4-ui-e2e.lock');
const LOCK_STALE_MS = 30 * 60_000;
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

for (;;) {
  try {
    mkdirSync(LOCK);
    break;
  } catch (e) {
    if (e.code !== 'EEXIST') throw e;
    try {
      if (Date.now() - statSync(LOCK).mtimeMs > LOCK_STALE_MS) rmSync(LOCK, { recursive: true, force: true });
    } catch {}
    await sleep(500);
  }
}
let status = 1;
try {
  const [cmd, ...args] = process.argv.slice(2);
  status = spawnSync(cmd, args, { stdio: 'inherit', shell: process.platform === 'win32' }).status ?? 1;
} finally {
  rmSync(LOCK, { recursive: true, force: true });
}
process.exit(status);
