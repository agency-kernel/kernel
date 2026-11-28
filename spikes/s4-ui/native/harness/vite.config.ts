// Headless test build of the Expo renderer: the same components, bundled with react-native aliased to
// react-native-web (what Expo's web target does with Metro).
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
export default defineConfig({
  root: r('.'),
  publicDir: r('../../out/public'),
  plugins: [react()],
  define: { __DEV__: 'false', 'process.env.EXPO_PUBLIC_S4_DOCS_URL': 'undefined' },
  resolve: {
    alias: [{ find: /^react-native$/, replacement: 'react-native-web' }],
    extensions: ['.web.tsx', '.web.ts', '.web.js', '.tsx', '.ts', '.js', '.json'],
  },
  build: { outDir: r('../../out/native-web'), emptyOutDir: true },
  preview: { port: 47302, strictPort: true },
});
