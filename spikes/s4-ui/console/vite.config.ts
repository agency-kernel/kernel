import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
// Two builds. The default one is the product: every page reads its real endpoint, and a page whose endpoint has not
// landed shows "not connected". `--mode fixtures` (dev, tests) reads fixtures/*.json instead, under a visible
// banner; the fixtures are compiled out of the product build (`__CONSOLE_FIXTURES__` is a constant, so the branch
// that imports them is dropped), so it can never show an invented number.
export default defineConfig(({ mode }) => ({
  root: r('.'),
  base: './',
  publicDir: false,
  define: { __CONSOLE_FIXTURES__: JSON.stringify(mode === 'fixtures') },
  plugins: [react()],
  build: { outDir: r(mode === 'fixtures' ? '../out/console-fixtures' : '../out/console'), emptyOutDir: true },
  preview: { port: mode === 'fixtures' ? 47312 : 47311, strictPort: true },
}));
