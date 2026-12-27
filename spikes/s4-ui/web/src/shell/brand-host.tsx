// The brand on the web (G-THEME-6-7-3): reads `theme/<tenant>/brand.json` once per tenant, then keeps the favicon and
// a link to the brand's font stylesheet in the document head for the scheme shown: a linked file, since the CSP
// (`default-src 'self'`) refuses an inline <style> (G-THEME-32). No file (a tenant without assets): nothing.
import { useEffect, useState } from 'react';
import { fetchRetrying } from '@s4/runtime';
import type { Brand } from './brand.ts';

/** `base`: where the app's files are, when not beside the page (the phone app's paths, native/src/shell). */
export function useBrand(tenant: string | undefined, scheme: string | undefined, base?: string): Brand | null {
  const at = (file: string) => (base ? `${base}/${file}` : file);
  const [all, setAll] = useState<Record<string, Brand> | null>(null);
  useEffect(() => {
    if (!tenant) return;
    let on = true;
    fetchRetrying(at(`theme/${encodeURIComponent(tenant)}/brand.json`))
      .then((r) => (r.ok ? r.json() : null))
      .then((j) => on && setAll(j && typeof j === 'object' ? j : null), () => on && setAll(null));
    return () => void (on = false);
  }, [tenant, base]);
  const brand = (all && scheme && all[scheme]) || null;
  useEffect(() => {
    if (!brand?.favicon) return;
    let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (!link) {
      link = document.createElement('link');
      link.rel = 'icon';
      document.head.appendChild(link);
    }
    link.href = at(brand.favicon);
  }, [brand?.favicon, base]);
  const href = brand?.fontsCss;
  useEffect(() => {
    let link = document.getElementById('brand-fonts') as HTMLLinkElement | null;
    if (!href) return void link?.remove();
    if (!link) {
      link = document.createElement('link');
      link.rel = 'stylesheet';
      link.id = 'brand-fonts';
      document.head.appendChild(link);
    }
    link.href = at(href);
  }, [href, base]);
  return brand;
}
