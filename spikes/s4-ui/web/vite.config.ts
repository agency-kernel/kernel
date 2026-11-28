import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
export default defineConfig({
  root: r('.'),
  publicDir: r('../out/public'),
  plugins: [react()],
  build: { outDir: r('../out/web'), emptyOutDir: true },
  preview: { port: 47301, strictPort: true },
});
