// The live preview: the product's own web blocks (webRegistry, renderNode), drawn in a frame with the web app's own
// stylesheet and the compiled theme as its CSS variables, exactly as the app sets them. The frame keeps the app's
// global styles away from the console. Sample content only: no tenant record is read.
import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { renderNode, type RenderCtx } from '@s4/runtime/host';
import { webRegistry } from '../../../web/src/registry.tsx';
import webCss from '../../../web/src/styles.css?inline';

export type Sample = { title: string; subtitle: string; action: string; tiles: { label: string; caption: string }[] };

const reg = webRegistry(['page-header@1', 'tile@1']);

function sampleCtx(theme: Record<string, string>, locale: string): RenderCtx {
  const rows: Record<string, unknown>[] = [{ value: 12 }];
  const ctx = {
    doc: { root: { type: 'stack', id: 'root', children: [] }, data: {}, strings: {}, nav: { items: [], more: [], groups: [], quick_actions: [] } },
    api: { kind: 'mock', decide: () => true, query: () => ({ rows, can: {} }), command: () => ({ ok: true }) },
    tick: 0,
    data: {},
    state: {},
    setState: () => {},
    scope: {},
    locale,
    sizeClass: 'large',
    theme,
    navigate: () => {},
    run: () => {},
    s: (_k: string, fallback?: string) => fallback ?? '',
  } as unknown as RenderCtx;
  ctx.render = (node) => renderNode(reg, node, ctx);
  return ctx;
}

export function Preview({ theme, sample, locale, label }: { theme: Record<string, string>; sample: Sample; locale: string; label: string }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [body, setBody] = useState<HTMLElement | null>(null);
  useEffect(() => {
    const doc = frame.current?.contentDocument;
    if (!doc) return;
    doc.open();
    doc.write('<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>');
    doc.close();
    const style = doc.createElement('style');
    style.textContent = webCss;
    doc.head.appendChild(style);
    setBody(doc.body);
    // the frame takes its content's height (no inner scroll)
    const fit = () => frame.current && (frame.current.style.height = `${doc.documentElement.scrollHeight}px`);
    const ro = new ResizeObserver(fit);
    ro.observe(doc.body);
    return () => ro.disconnect();
  }, []);
  const vars = useMemo(() => Object.fromEntries(Object.entries(theme).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v])), [theme]);
  useEffect(() => {
    const root = body?.ownerDocument.documentElement;
    if (root) for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
  }, [body, vars]);
  const ctx = sampleCtx(theme, locale);
  const nodes = [
    { type: 'block', id: 'header', block: 'page-header@1', props: { title: sample.title, subtitle: sample.subtitle, icon: 'calendar' }, actions: [{ route: 'page.home', label: sample.action, presentation: 'button' }] },
    {
      type: 'grid',
      id: 'tiles',
      props: { columns: 2 },
      children: sample.tiles.map((t, i) => ({ type: 'block', id: `tile_${i}`, block: 'tile@1', props: { query: 'q.sample', label: t.label, value: 'value', format: 'integer', caption: t.caption, tone: i ? 'info' : 'brand', icon: 'chart' } })),
    },
  ];
  return (
    <>
      <iframe ref={frame} className="preview-frame" title={label} data-testid="theme-preview" />
      {body &&
        createPortal(
          <div className="app" data-state="ready" data-scheme={theme['mode.scheme']} style={{ ...(vars as object), padding: 'var(--space-5)', display: 'flex', flexDirection: 'column', gap: 'var(--space-4)' }}>
            {nodes.map((n) => renderNode(reg, n as never, ctx))}
          </div>,
          body,
        )}
    </>
  );
}
