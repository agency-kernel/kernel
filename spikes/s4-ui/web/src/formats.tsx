// The web side of the formats registry (runtime/src/registry/formats.ts): one renderer per kind of format. The text
// always comes from the registry (or from the caller, for option labels); this only adds the element around it.
// Anything unknown (format, tone, a value a link cannot carry) renders as plain text: the fallback rule.
import type { ReactNode } from 'react';
import { formatOf, formatValue, pillTone, toneCssVar, type FormatOptions } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';

/** The options a document gives every format: the tenant's declared currency (when the document carries one). */
export function formatOptions(ctx: RenderCtx, tones?: unknown, zone?: string): FormatOptions {
  const cur = (ctx.doc as any)?.settings?.currency;
  const o: FormatOptions = {};
  if (zone) o.zone = zone;
  if (typeof cur === 'string') o.currency = cur;
  if (tones && typeof tones === 'object' && !Array.isArray(tones)) o.tones = tones as Record<string, string>;
  return o;
}

const EMAIL = /^[^\s@<>()"]+@[^\s@<>()"]+\.[^\s@<>()"]+$/;
const PHONE = /^\+?[0-9 ().-]{3,32}$/;

/** A value drawn in its format. `text` replaces the registry's text (an option's label) but not the rendering. */
export function Formatted({ v, format, ctx, tones, zone, text }: { v: unknown; format: string | undefined; ctx: RenderCtx; tones?: unknown; zone?: string; text?: string }): ReactNode {
  const o = formatOptions(ctx, tones, zone);
  const shown = text ?? formatValue(v, format, ctx.locale, o);
  const f = formatOf(format);
  if (!f || v === null || v === undefined || v === '') return shown;
  switch (f.render) {
    case 'pill': {
      const tone = pillTone(v, o);
      return (
        <span className="badge pill" data-tone={tone} style={{ color: toneCssVar(tone) }}>
          {shown}
        </span>
      );
    }
    case 'progress': {
      const n = Number(v);
      if (!Number.isFinite(n)) return shown;
      return (
        <span className="progress">
          <progress max={1} value={Math.min(1, Math.max(0, n))} aria-hidden="true" /> {shown}
        </span>
      );
    }
    case 'mailto':
      return typeof v === 'string' && EMAIL.test(v) ? <a href={`mailto:${v}`}>{shown}</a> : shown;
    case 'tel':
      return typeof v === 'string' && PHONE.test(v) ? <a href={`tel:${v.replace(/[^+0-9]/g, '')}`}>{shown}</a> : shown;
    default:
      return shown;
  }
}
