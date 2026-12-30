// The console reads the same design tokens as web and native (docs/design-system.md): the platform's own theme in the
// Modern look, as CSS variables on the page (`var(--color-text-muted)`), and the console's styles read only those
// (ds-console-shared). An agency's console draws in that agency's live theme instead, once it is read.
import { useEffect, type RefObject } from 'react';
import { layersOf } from '@s4/compiler/src/look.ts';
import { compileTheme } from '@s4/compiler/src/tokens.ts';
import core from '../../fixtures/core/tokens.core.tokens.json';
import resolver from '../../fixtures/core/tokens.resolver.json';
import { drawnPack, type ThemeConfig } from './theme-model';

type Size = 'compact' | 'expanded';
const vars = (css: Record<string, string>) => Object.fromEntries(Object.entries(css).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v])) as Record<`--${string}`, string>;
const { overlay, pack } = layersOf(resolver, { look: 'modern' });
/** The console's tokens at one size class, by CSS variable. Its styles are light only today, so its tokens are too. */
export function consoleTokens(size: Size): Record<`--${string}`, string> {
  return vars(compileTheme(core, resolver, overlay, 'light', 'comfortable', pack, size));
}

/** An agency's tokens at one size class: its pack as it draws, its live palette over it (as the Theme page compiles it). */
export function agencyTokens(theme: Pick<ThemeConfig, 'pack' | 'overlay'>, size: Size): Record<`--${string}`, string> {
  return vars(compileTheme(core, resolver, theme.overlay, 'light', 'comfortable', drawnPack(theme.pack), size));
}

/** Puts `tokens` on `root`, and again when the window passes the phone's width; the returned function takes them off. */
function put(root: HTMLElement, tokens: (size: Size) => Record<string, string>): () => void {
  const phone = window.matchMedia('(max-width: 599px)');
  let on: string[] = [];
  const set = () => {
    const t = tokens(phone.matches ? 'compact' : 'expanded');
    on = Object.keys(t);
    for (const [k, v] of Object.entries(t)) root.style.setProperty(k, v);
  };
  phone.addEventListener('change', set);
  set();
  return () => {
    phone.removeEventListener('change', set);
    for (const k of on) root.style.removeProperty(k);
  };
}

/** The platform's tokens on the page. */
export function applyTokens(root: HTMLElement) {
  put(root, consoleTokens);
}

/** An agency's theme on its console (`root`): while it is not read, or refused, the platform's stay; another
 *  agency's tokens never outlive their agency. */
export function useAgencyLook(root: RefObject<HTMLElement | null>, theme: Pick<ThemeConfig, 'pack' | 'overlay'> | null) {
  useEffect(() => {
    const el = root.current;
    if (!el || !theme) return;
    return put(el, (size) => agencyTokens(theme, size));
  }, [root, theme]);
}
