// `filter-panel@1` on the web: one widget per field (chips, a date range, preset spans, a reference picker, yes/no;
// yes/no over a reference is "has one"; free text, G-PCA-17), fields past `more_after` folded behind "More filters",
// applied as soon as it changes (typed text on Enter or when the input is left), to the page state its target tables
// read. A widget whose kind does not fit the field or whose operator the server does not serve for it renders nothing;
// so does an unknown kind. G-RESP-3: below 768 px (`presentation: auto`) the panel is a button and a bottom sheet
// whose widgets change a draft, applied when the sheet closes.
import { useEffect, useRef, useState } from 'react';
import { countText, interpolate, stateKey, type RecordsApi, type Row } from '@s4/runtime';
import { useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { useTargetMeta } from './hooks.ts';
import { textHint, activeCount, fieldOf, filterOf, optionsOf, presetKey, presetsOf, shown, splitMore, stateOf, wireType, yesNoKey, assign, type PanelField, type PanelState, type PanelValue, type Preset } from './logic.ts';
import './styles.css';
import { FilterSheet, useSheet } from '../filter-sheet/web.tsx';

export function presetLabel(ctx: RenderCtx, p: Preset): string {
  if (typeof p === 'string') return ctx.s(`filter.span.${p}`, p);
  return interpolate(ctx.s(`filter.panel.${p.span}`, p.span === 'last_days' ? 'Last {n} days' : 'Next {n} days'), { n: String(p.n) });
}

type WidgetProps = { f: PanelField; v: PanelValue; set: (v: PanelValue) => void; ctx: RenderCtx; id: string; live?: boolean };

function Toggle({ on, label, onClick }: { on: boolean; label: string; onClick: () => void }) {
  return (
    <button type="button" className="chip" aria-pressed={on} onClick={onClick}>
      {label}
    </button>
  );
}

/** Chips and the reference picker list options from a query (its rows) or from the field's own closed list. */
function useOptions(f: PanelField, ctx: RenderCtx) {
  return useBinding({}, ctx, {}, f.query).res.rows as Row[];
}

/** G-PCA-17: typed text, sent when the reader presses Enter or leaves the input (not on every key: one list request
 *  per search); a value cleared from outside (Clear, a saved view) shows at once. In a filter sheet (`live`) the input
 *  is the sheet's draft itself (one state, so no key is lost or put back), which sends nothing until the sheet closes:
 *  Escape then applies the typed words too. */
function TextWidget({ name, field, op, value, set, id, ctx, live }: { name: string; field: string; op?: string; value: string; set: (v: PanelValue) => void; id: string; ctx: RenderCtx; live?: boolean }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const apply = () => draft.trim() !== value.trim() && set({ value: draft.trim() });
  if (live)
    return (
      <div className="fp-field" data-field={field} data-kind="text">
        <label htmlFor={id}>{name}</label>
        <input id={id} type="search" value={value} placeholder={ctx.s(...textHint(op))} onChange={(e) => set({ value: e.target.value })} />
      </div>
    );
  return (
    <div className="fp-field" data-field={field} data-kind="text">
      <label htmlFor={id}>{name}</label>
      <input id={id} type="search" value={draft} placeholder={ctx.s(...textHint(op))} onChange={(e) => setDraft(e.target.value)} onBlur={apply} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), apply())} />
    </div>
  );
}

function Widget({ f, v, set, ctx, id, meta, live }: WidgetProps & { meta: any }) {
  const fm = shown(f, meta);
  const rows = useOptions(f, ctx);
  if (!fm) return null;
  const name = f.label ?? fm.label ?? f.field;
  switch (f.kind) {
    case 'chips': {
      const opts = optionsOf(f, fm, meta, rows);
      if (!opts.length) return null;
      const values = v.values ?? [];
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="chips">
          <legend>{name}</legend>
          <div className="chips">
            {opts.map((o) => (
              <Toggle key={o.value} on={values.includes(o.value)} label={o.label} onClick={() => set({ values: values.includes(o.value) ? values.filter((x) => x !== o.value) : [...values, o.value] })} />
            ))}
          </div>
        </fieldset>
      );
    }
    case 'ref': {
      const opts = optionsOf(f, fm, meta, rows);
      return (
        <div className="fp-field" data-field={f.field} data-kind="ref">
          <label htmlFor={id}>{name}</label>
          <select id={id} value={v.value ?? ''} onChange={(e) => set({ value: e.target.value })}>
            <option value="">{ctx.s('filter.any', 'Any')}</option>
            {opts.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </div>
      );
    }
    case 'yes_no': {
      // a boolean, or "has one" over a reference (kept beside a picker on the same field)
      const k = yesNoKey(wireType(fm));
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="yes_no">
          <legend>{name}</legend>
          <div className="chips">
            {(['', 'true', 'false'] as const).map((x) => (
              <Toggle key={x} on={(v[k] ?? '') === x} label={x === '' ? ctx.s('filter.any', 'Any') : x === 'true' ? ctx.s('filter.panel.yes', 'Yes') : ctx.s('filter.panel.no', 'No')} onClick={() => set(k === 'present' ? { ...v, present: x } : { value: x })} />
            ))}
          </div>
        </fieldset>
      );
    }
    case 'date_range':
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="date_range">
          <legend>{name}</legend>
          <span className="fp-range">
            <label>
              {ctx.s('filter.from', 'From')}
              <input type="date" value={v.from ?? ''} max={v.to || undefined} onChange={(e) => set({ ...v, from: e.target.value })} />
            </label>
            <label>
              {ctx.s('filter.to', 'To')}
              <input type="date" value={v.to ?? ''} min={v.from || undefined} onChange={(e) => set({ ...v, to: e.target.value })} />
            </label>
          </span>
        </fieldset>
      );
    case 'presets': {
      const ps = presetsOf(f, meta);
      if (!ps.length) return null;
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="presets">
          <legend>{name}</legend>
          <div className="chips">
            {ps.map((p) => {
              const k = presetKey(p);
              return <Toggle key={k} on={v.preset === k} label={presetLabel(ctx, p)} onClick={() => set({ preset: v.preset === k ? '' : k })} />;
            })}
          </div>
        </fieldset>
      );
    }
    case 'ranges': {
      // G-PCW-19: named ranges of a number, one pressed at a time (pressed again: none)
      const rs = f.ranges ?? [];
      if (!rs.length) return null;
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="ranges">
          <legend>{name}</legend>
          <div className="chips">
            {rs.map((r, i) => (
              <Toggle key={i} on={v.range === String(i)} label={r.label} onClick={() => set({ range: v.range === String(i) ? '' : String(i) })} />
            ))}
          </div>
        </fieldset>
      );
    }
    case 'text':
      return <TextWidget name={name} field={f.field} op={f.op} value={v.value ?? ''} set={set} id={id} ctx={ctx} live={live} />;
    default:
      return null;
  }
}

function parse(s: string | undefined): unknown {
  if (!s) return null;
  try {
    return JSON.parse(s);
  } catch {
    return undefined;
  }
}

export function FilterPanel({ node, ctx }: NodeProps) {
  const p = node.props;
  const targets: string[] = p.targets ?? [];
  const fields: PanelField[] = (p.fields ?? []).filter((f: any) => f && typeof f.field === 'string');
  const meta = useTargetMeta(ctx, targets[0]);
  const current: string = ctx.state?.[stateKey.filter(targets[0])] ?? '';
  const [state, setPanel] = useState<PanelState>({});
  const [emitted, setEmitted] = useState('');
  const [custom, setCustom] = useState(false);
  // "More filters" stays open once opened, also when its last value is cleared (a text being corrected)
  const [moreOpen, setMoreOpen] = useState(false);
  const sheet = useSheet(p.presentation);
  // The sheet's draft is applied only once a widget or Reset changed it (`touched`): closing an untouched sheet, or the
  // width crossing 768 px with the sheet shut, keeps a filter set from outside (a saved view) the panel cannot show.
  // The width crossing 768 px while a touched sheet is open (a tablet turned, a window resized) unmounts the sheet: its
  // draft is applied then, as closing the sheet does, so the inline panel never shows values the list does not use.
  const touched = useRef(false);
  const applyDraft = useRef<() => void>(() => undefined);
  const wasSheet = useRef(sheet);
  useEffect(() => {
    if (wasSheet.current && !sheet) applyDraft.current();
    wasSheet.current = sheet;
  }, [sheet]);
  // A filter set from outside (a saved view) shows in the widgets when it can; otherwise the panel says so.
  useEffect(() => {
    if (current === emitted) return;
    setEmitted(current);
    const s = stateOf(fields, parse(current));
    setCustom(s === null);
    if (s) setPanel(s);
  }, [current]);
  if (!targets.length || (ctx.api as RecordsApi).kind !== 'records') return null;
  const typeOf = (name: string) => wireType(fieldOf(meta, name));
  const emit = (sent: PanelState) => {
    // typed words are kept as typed while a sheet is open; applied, they are trimmed, as the filter sent is
    const next: PanelState = Object.fromEntries(Object.entries(sent).map(([k, v]) => [k, v.value === undefined ? v : { ...v, value: v.value.trim() }]));
    setPanel(next);
    const f = filterOf(fields, next, typeOf);
    const json = f ? JSON.stringify(f) : '';
    setEmitted(json);
    setCustom(false);
    for (const t of targets) ctx.setState?.(stateKey.filter(t), json || null);
  };
  // in the sheet a widget changes the draft only; closing the sheet applies it
  const change = (next: PanelState) => {
    if (!sheet) return emit(next);
    touched.current = true;
    setPanel(next);
  };
  const title: string = p.title ?? ctx.s('filter.title', 'Filters');
  const n = activeCount(fields, state, typeOf);
  // Fields past `more_after` fold behind "More filters" (open while one of them holds a value).
  const { main, more } = splitMore(fields.map((f, i) => ({ f, i })), p.more_after);
  const widget = ({ f, i }: { f: PanelField; i: number }) => (
    <Widget key={`${f.field}-${i}`} f={f} v={state[f.field] ?? {}} meta={meta} ctx={ctx} id={`${node.id}-${i}`} live={sheet} set={(v) => change({ ...state, [f.field]: assign(state[f.field], v) })} />
  );
  const nMore = activeCount(more.map((x) => x.f), state, typeOf);
  const moreLabel = ctx.s('filter.panel.more', 'More filters');
  const body = (
    <>
      {main.map(widget)}
      {more.length > 0 && (
        <details className="fp-more" data-more open={nMore > 0 || moreOpen || undefined} onToggle={(e) => setMoreOpen(e.currentTarget.open)}>
          <summary>
            <span aria-hidden="true" className="fp-chevron" />
            {moreLabel}
            {nMore > 0 && <span className="badge">{countText(ctx, 'filter.panel.count', nMore, '{n} set')}</span>}
          </summary>
          <div role="group" aria-label={moreLabel} className="fp-body">
            {more.map(widget)}
          </div>
        </details>
      )}
      {custom && <p role="status">{ctx.s('filter.panel.custom', 'A filter this panel cannot show is in use.')}</p>}
      {!sheet && (n > 0 || custom) && (
        <button type="button" className="btn" onClick={() => emit({})}>
          {ctx.s('filter.clear', 'Clear')}
        </button>
      )}
    </>
  );
  const count = n > 0 ? countText(ctx, 'filter.panel.count', n, '{n} set') : '';
  const applySheet = () => {
    if (!touched.current) return;
    touched.current = false;
    const f = filterOf(fields, state, typeOf);
    if ((f ? JSON.stringify(f) : '') !== emitted || custom) emit(state);
  };
  applyDraft.current = applySheet;
  if (sheet)
    return (
      <FilterSheet
        node={node.id}
        title={title}
        count={count}
        filter={current || undefined}
        labels={{ apply: ctx.s('filter.apply', 'Apply'), reset: ctx.s('filter.clear', 'Clear'), dismiss: ctx.s('filter.sheet.dismiss', 'Hide filters') }}
        apply={applySheet}
        reset={() => {
          touched.current = true;
          setPanel({});
          setCustom(false);
        }}
        canReset={n > 0 || custom}
      >
        {body}
      </FilterSheet>
    );
  if (p.collapsible)
    return (
      <details className="block filter-panel" data-node={node.id} data-filter={current || undefined}>
        <summary>
          <span aria-hidden="true" className="fp-chevron" />
          {title}
          {count && <span className="badge">{count}</span>}
        </summary>
        <div role="group" aria-label={title} className="fp-body">
          {body}
        </div>
      </details>
    );
  return (
    <section className="block filter-panel" data-node={node.id} data-filter={current || undefined} aria-label={title}>
      <h2>
        {title}
        {count && <span className="badge">{count}</span>}
      </h2>
      <div className="fp-body">{body}</div>
    </section>
  );
}
