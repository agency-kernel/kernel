import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';
import { cpSync, existsSync, readFileSync, statSync } from 'node:fs';
import { join, normalize } from 'node:path';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
const outDir = process.env.S4_OUT_DIR ?? r('../out/web');
// The app's own files (web/public: the service worker and the offline page, f-phone-app) next to the build. The
// public folder above is the documents' (spike or one tenant), so these are copied after the build; they replace a
// file of the same name there (a build whose public folder is an earlier build already holds them). The dev server
// serves their icons and settings (svg, json) from web/public too, so the page finds them there; never the service
// worker, which would keep dev builds.
const TYPES: Record<string, string> = { '.svg': 'image/svg+xml', '.json': 'application/json' };
const appFiles = {
  name: 's4-app-files',
  closeBundle() {
    cpSync(r('public'), outDir, { recursive: true, force: true });
  },
  configureServer(server: { middlewares: { use(f: (req: { url?: string }, res: any, next: () => void) => void): void } }) {
    const root = r('public');
    server.middlewares.use((req, res, next) => {
      let path: string;
      try {
        path = decodeURIComponent((req.url ?? '').split(/[?#]/)[0]);
      } catch {
        return next();
      }
      const file = normalize(join(root, path));
      const type = TYPES[path.slice(path.lastIndexOf('.'))];
      if (!type || !file.startsWith(root + '/') || !existsSync(file) || !statSync(file).isFile()) return next();
      res.setHeader('content-type', type);
      res.end(readFileSync(file));
    });
  },
};
export default defineConfig({
  root: r('.'),
  // relative asset URLs: the same build runs at the site root (tests) and under the server's /app/ (product)
  base: './',
  // the documents and files served next to the app: the spike's (every fixture tenant, for the tests) unless
  // scripts/build-app.ts points at one tenant's product build
  publicDir: process.env.S4_PUBLIC_DIR ?? r('../out/public'),
  plugins: [react(), appFiles],
  build: { outDir, emptyOutDir: true },
  preview: { port: 47301, strictPort: true },
});
