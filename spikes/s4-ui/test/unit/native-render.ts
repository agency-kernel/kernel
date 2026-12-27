// Helpers for the native block tests: render React Native components to markup through react-native-web (the same
// library the Expo web export draws with), and a render context over the records door with fixed strings.
import Module, { register } from 'node:module';
import type { ReactElement } from 'react';

// ES modules resolve through the hook; the native package is CommonJS to tsx (no `"type": "module"`), so its
// `require` resolves through the CommonJS resolver, aliased the same way.
register('./native-alias.mjs', import.meta.url);
const M = Module as unknown as { _resolveFilename(req: string, ...rest: unknown[]): string };
const resolveFilename = M._resolveFilename;
M._resolveFilename = function (req: string, ...rest: unknown[]) {
  // the icons' SVG in its browser build (`.web.js`, which the web export's bundler picks by itself)
  const svg = (rest[0] as { filename?: string } | undefined)?.filename?.includes('react-native-svg') && req === './elements';
  const at = req === 'react-native-svg' ? 'react-native-svg/lib/commonjs/ReactNativeSVG.web.js' : svg ? './elements.web.js' : req;
  return resolveFilename.call(this, at === 'react-native' ? 'react-native-web' : at, ...rest);
};
const { renderToStaticMarkup } = await import('react-dom/server');

export const html = (el: ReactElement): string => renderToStaticMarkup(el);
/** The visible text of markup, tags dropped, spaces collapsed. */
export const textOf = (h: string): string => h.replace(/<[^>]+>/g, ' ').replace(/&amp;/g, '&').replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/\s+/g, ' ').trim();

export const STRINGS: Record<string, string> = {
  'table.empty': 'Nothing here yet',
  'table.actions': 'Actions',
  'action.unavailable': 'Not available',
  'action.unavailable_in': 'Not possible while {state}',
  'reason.access.query_denied': 'You cannot see this list ({query}).',
};

export function recordsCtx(over: Record<string, unknown> = {}): any {
  return {
    doc: { strings: STRINGS, settings: { currency: 'EUR' }, root: { type: 'stack', id: 'root', children: [] } },
    api: { kind: 'records', queries: {} },
    tick: 0,
    data: {},
    state: {},
    setState() {},
    scope: {},
    locale: 'en',
    sizeClass: 'compact',
    theme: {},
    navigate() {},
    run() {},
    render: () => null,
    s: (k: string, f?: string) => STRINGS[k] ?? f ?? k,
    ...over,
  };
}
