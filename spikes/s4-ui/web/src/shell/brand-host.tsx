// The brand on the web (G-THEME-6-7-3): reads `theme/<tenant>/brand.json` once per tenant, then keeps the favicon and
// the brand's @font-face rules in the document head for the scheme shown. No file (a tenant without assets): nothing.
import { useEffect, useState } from 'react';
import { fontFaceCss, type Brand } from './brand.ts';

export function useBrand(tenant: string | undefined, scheme: string | undefined): Brand | null {
  const [all, setAll] = useState<Record<string, Brand> | null>(null);
  useEffect(() => {
    if (!tenant) return;
    let on = true;
    fetch(`./theme/${encodeURIComponent(tenant)}/brand.json`)
      .then((r) => (r.ok ? r.json() : null))
      .then((j) => on && setAll(j && typeof j === 'object' ? j : null), () => on && setAll(null));
    return () => void (on = false);
  }, [tenant]);
  const brand = (all && scheme && all[scheme]) || null;
  useEffect(() => {
    if (!brand?.favicon) return;
    let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (!link) {
      link = document.createElement('link');
      link.rel = 'icon';
      document.head.appendChild(link);
    }
    link.href = brand.favicon;
  }, [brand?.favicon]);
  const css = brand ? fontFaceCss(brand.fonts) : '';
  useEffect(() => {
    let style = document.getElementById('brand-fonts');
    if (!css) return void style?.remove();
    if (!style) {
      style = document.createElement('style');
      style.id = 'brand-fonts';
      document.head.appendChild(style);
    }
    style.textContent = css;
  }, [css]);
  return brand;
}
