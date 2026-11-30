import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
export default defineConfig({
  root: r('.'),
  // relative asset URLs: the same build runs at the site root (tests) and under the server's /app/ (product)
  base: './',
  // the documents and files served next to the app: the spike's (every fixture tenant, for the tests) unless
  // scripts/build-app.ts points at one tenant's product build
  publicDir: process.env.S4_PUBLIC_DIR ?? r('../out/public'),
  plugins: [react()],
  build: { outDir: process.env.S4_OUT_DIR ?? r('../out/web'), emptyOutDir: true },
  preview: { port: 47301, strictPort: true },
});
