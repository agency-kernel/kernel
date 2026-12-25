// The web side of the formats registry (runtime/src/registry/formats.ts): one renderer per kind of format. The text
// always comes from the registry (or from the caller, for option labels); this only adds the element around it.
// Anything unknown (format, tone, a value a link cannot carry) renders as plain text: the fallback rule.
import { Fragment, type ReactNode } from 'react';
import { Icon } from './icons.tsx';
import { avatarOf, blankValue, bothTimes, counterOf, counterTone, elapsedOf, formatHref, formatOf, formatValue, iconFor, labelsOf, pillTone, stepsOf, toneCssVar, toneOf, type FormatOptions, type StepConfig } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';

/** The options a document gives every format: the tenant's declared currency (when the document carries one), and
 *  both times when its tenant shows them (bothTimes). */
export function formatOptions(ctx: RenderCtx, tones?: unknown, zone?: string, steps?: readonly StepConfig[]): FormatOptions {
  const cur = (ctx.doc as any)?.settings?.currency;
  const o: FormatOptions = { ...bothTimes(ctx.doc) };
  if (zone) o.zone = zone;
  if (typeof cur === 'string') o.currency = cur;
  if (tones && typeof tones === 'object' && !Array.isArray(tones)) o.tones = tones as Record<string, string>;
  if (Array.isArray(steps)) o.steps = steps;
  return o;
}

/**
 * A value drawn in its format. `text` replaces the registry's text (an option's label) but not the rendering.
 * `inLink`: the value sits inside a link already (a row's first cell), so it adds no link of its own.
 */
export function Formatted({ v, format, ctx, tones, icons, steps, zone, text, inLink }: { v: unknown; format: string | undefined; ctx: RenderCtx; tones?: unknown; icons?: unknown; steps?: readonly StepConfig[]; zone?: string; text?: string; inLink?: boolean }): ReactNode {
  const o = formatOptions(ctx, tones, zone, steps);
  const shown = text ?? formatValue(v, format, ctx.locale, o);
  const f = formatOf(format);
  if (!f || v === null || v === undefined || v === '') return shown;
  switch (f.render) {
    case 'pill': {
      const tone = pillTone(v, o);
      // G-PCL-6: a value the column's icon map names is an outlined pill, its icon before its text, all in its tone
      const icon = iconFor(icons, v);
      if (icon)
        return (
          <span className="badge pill outlined" data-tone={tone} data-icon={icon} style={{ color: toneCssVar(tone), borderColor: toneCssVar(tone) }}>
            <Icon name={icon} />
            {shown}
          </span>
        );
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
    // a date span (G-PCC-PW4): its start, a bar with today's place on it, its end; the registry's text is the accessible
    // name. The bar shows only with both ends; one end alone is the text.
    case 'timeline': {
      const done = elapsedOf(v, new Date(), o.zone);
      if (done === null) return shown;
      const [from, to] = shown.split(' – ');
      return (
        <span className="timeline" role="img" aria-label={shown}>
          <span className="timeline-end">{from}</span>
          <span className="timeline-bar" data-elapsed={done.toFixed(3)}>
            <span className="timeline-done" style={{ width: `${done * 100}%` }} />
            {done > 0 && done < 1 && <span className="timeline-today" style={{ left: `${done * 100}%` }} />}
          </span>
          <span className="timeline-end">{to}</span>
        </span>
      );
    }
    // one icon per step, done or not; the registry's text is the accessible name (`1/3 · Email ✓ · …`)
    case 'steps': {
      const s = stepsOf(v, o);
      if (!s) return shown;
      return (
        <span className="steps" role="img" aria-label={shown}>
          {s.map((x) => (
            <span key={x.key} className="step" data-met={x.met ? 'true' : 'false'} title={x.label} style={{ color: toneCssVar(x.met ? 'success' : 'neutral'), opacity: x.met ? 1 : 0.45 }}>
              <Icon name={x.icon ?? 'check'} />
            </span>
          ))}
        </span>
      );
    }
    // one neutral chip per item of a list of references (G-PCA-8), wrapping; the registry's text is the accessible name
    case 'chips': {
      const l = labelsOf(v);
      if (!l || !l.length) return shown;
      return (
        <span className="chips" role="list" aria-label={shown} style={{ display: 'inline-flex', flexWrap: 'wrap', gap: '0.25rem' }}>
          {l.map((x, i) => (
            <span key={i} role="listitem" className="badge pill" data-tone="neutral" style={{ color: toneCssVar('neutral') }}>
              {x}
            </span>
          ))}
        </span>
      );
    }
    // G-UIK-3: `2/5` as a pill, its tone from the registry's counterTone
    case 'counter': {
      const c = counterOf(v);
      if (!c) return shown;
      const tone = counterTone(c);
      return (
        <span className="badge pill counter" data-tone={tone} data-complete={tone === 'success' ? 'true' : 'false'} style={{ color: toneCssVar(tone) }}>
          {shown}
        </span>
      );
    }
    // G-UIK-3: the initials on the name's own category tone (decoration only), then the name
    case 'avatar': {
      const a = avatarOf(shown, ctx.locale);
      if (!a) return shown;
      return (
        <span className="avatar-cell">
          <span className="avatar" aria-hidden="true" data-tone={a.tone} style={{ color: toneCssVar(a.tone) }}>
            {a.initials}
          </span>
          <span>{shown}</span>
        </span>
      );
    }
    case 'mailto':
    case 'tel': {
      const href = inLink ? null : formatHref(format, v);
      return href ? <a href={href}>{shown}</a> : shown;
    }
    default:
      return shown;
  }
}

/**
 * A table cell's frame (Phase 1 cells): an optional registry icon before the value and an optional muted second
 * line (another field of the row). With neither, the value alone, unchanged.
 */
export function CellFrame({ icon, secondary, children }: { icon?: string; secondary?: ReactNode; children: ReactNode }): ReactNode {
  if (!icon && secondary === undefined) return children;
  return (
    <span className="cell-frame">
      <span className="cell-main">
        {icon ? <Icon name={icon} /> : null}
        <span>{children}</span>
      </span>
      {secondary !== undefined ? <span className="cell-secondary">{secondary}</span> : null}
    </span>
  );
}

/**
 * A table cell's second line (G-UIK-3): the secondary field's text, or, when the column names `secondary_as`, the
 * value drawn in that format (a pill under the value). One helper for both table renderers (records and mock).
 */
export function secondLine(v: unknown, text: string, as: { format: string; tone_map?: unknown } | undefined, ctx: RenderCtx, zone?: string): ReactNode {
  // G-PCL-14: an empty second field draws no second line, never a dash under the value
  if (blankValue(v)) return undefined;
  return as ? <Formatted v={v} format={as.format} ctx={ctx} tones={as.tone_map} zone={zone} text={text} /> : breakable(text);
}


/**
 * G-PCL-14: a long address (an email, a web or file name) may break after its `@` and before its dots and slashes
 * on a narrow screen, not in the middle of a word. Other text is returned unchanged.
 */
export function breakable(text: string): ReactNode {
  // only an address: an email, a URL, a host name of two dots or more, or a path to a file (not "3.5" or "N/A",
  // rev5 #197)
  if (/\s/.test(text.trim()) || !/@|:\/\/|^[a-z0-9-]+(\.[a-z0-9-]+){2,}$|\/.*\.[a-z0-9]+$/i.test(text)) return text;
  const parts = text.split(/(?<=@)|(?=[./])/);
  if (parts.length < 2) return text;
  return parts.map((part, i) => (i === 0 ? part : <Fragment key={i}><wbr />{part}</Fragment>));
}

/** A tile's accent (Phase 1 tiles): a threshold's tone when one holds, else the tile's own tone, else none. */
export function tileTone(threshold: 'warning' | 'danger' | 'neutral', tone: unknown): string {
  if (threshold !== 'neutral') return threshold;
  return tone === undefined ? 'neutral' : toneOf(tone);
}
/** The tile's accent border, a tone token's colour; none for neutral. */
export function tileAccent(tone: string): { borderLeft?: string } {
  return tone === 'neutral' ? {} : { borderLeft: `4px solid ${toneCssVar(toneOf(tone))}` };
}

/** The format options a table column carries (G25): its pill's value -> tone map and its steps; its value -> icon
 *  map (G-PCL-6). */
export function columnFormat(col: unknown): { tones?: unknown; icons?: unknown; steps?: readonly StepConfig[] } {
  if (!col || typeof col !== 'object') return {};
  const c = col as { tone_map?: unknown; tones?: unknown; icon_map?: unknown; steps?: readonly StepConfig[] };
  return { tones: c.tone_map ?? c.tones, ...(c.icon_map ? { icons: c.icon_map } : {}), steps: c.steps };
}

/** A list card's badge tone map: the `tone_map` of the column that shows the badge field (G25), so the badge pill and
 *  the stripe take the same tone as that column's pill; none: the plain pill tones. */
export function cardTones(card: { title?: string; badge?: string; tones?: unknown } | undefined, columns: readonly unknown[] | undefined): unknown {
  if (!card?.badge) return undefined;
  if (card.tones !== undefined) return card.tones;
  const col = (columns ?? []).find((c) => !!c && typeof c === 'object' && (c as { field?: unknown }).field === card.badge);
  return columnFormat(col).tones;
}
/** A list card's accent (card.accent.width wide): the tone of its badge value in the card's tone map; none when neutral. */
export function cardAccent(v: unknown, tones: unknown, ctx: RenderCtx): { tone: string; style?: { boxShadow: string } } {
  const tone = badgeTone(v, tones, ctx);
  return tone === 'neutral' ? { tone } : { tone, style: { boxShadow: `inset var(--card-accent-width) 0 0 0 ${toneCssVar(tone)}, var(--card-shadow)` } };
}
function badgeTone(v: unknown, tones: unknown, ctx: RenderCtx): ReturnType<typeof pillTone> {
  return v === null || v === undefined || v === '' ? ('neutral' as const) : pillTone(v, formatOptions(ctx, tones));
}
