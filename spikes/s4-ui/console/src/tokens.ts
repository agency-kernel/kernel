// The console reads the same design tokens as web and native (docs/design-system.md): the platform's own theme in the
// Modern look, as CSS variables on the page (`var(--color-text-muted)`). Row ds-console-shared moves the console's
// styles onto them; until then they are there to be read and change nothing.
import { layersOf } from '@s4/compiler/src/look.ts';
import { compileTheme } from '@s4/compiler/src/tokens.ts';
import core from '../../fixtures/core/tokens.core.tokens.json';
import resolver from '../../fixtures/core/tokens.resolver.json';

const { overlay, pack } = layersOf(resolver, { look: 'modern' });
/** The console's tokens at one size class, by CSS variable. Its styles are light only today, so its tokens are too. */
export function consoleTokens(size: 'compact' | 'expanded'): Record<`--${string}`, string> {
  return Object.fromEntries(Object.entries(compileTheme(core, resolver, overlay, 'light', 'comfortable', pack, size)).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v]));
}

/** Puts the tokens on the page, and again when the window passes the phone's width. */
export function applyTokens(root: HTMLElement) {
  const phone = window.matchMedia('(max-width: 599px)');
  const set = () => Object.entries(consoleTokens(phone.matches ? 'compact' : 'expanded')).forEach(([k, v]) => root.style.setProperty(k, v));
  phone.addEventListener('change', set);
  set();
}
