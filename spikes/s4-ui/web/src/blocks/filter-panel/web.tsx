// `filter-panel@1` on the web: one widget per field (chips, a date range, preset spans, a reference picker, yes/no;
// yes/no over a reference is "has one"; free text, G-PCA-17), fields past `more_after` folded behind "More filters",
// applied as soon as it changes (typed text on Enter or when the input is left), to the page state its target tables
// read. A widget whose kind does not fit the field or whose operator the server does not serve for it renders nothing;
// so does an unknown kind. G-RESP-3: below 768 px (`presentation: auto`) the panel is a button and a bottom sheet
// whose widgets change a draft, applied when the sheet closes.
import { useEffect, useMemo, useRef, useState } from 'react';
import { countText, interpolate, stateKey, type EntityMeta, type FieldMeta, type RecordsApi, type Row, type Term } from '@s4/runtime';
import { useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { metaFor, targetEntity, useLinkedMetas, useServedValues, useTargetMeta, useValuesInUse, valuesNote } from './hooks.ts';
import { textHint, activeCount, besides, findable, valueChoices, fieldOf, filterOf, optionsOf, presetKey, presetsOf, held, readsValues, servedName, shown, splitMore, startOf, stateOf, wireType, withLocked, withLockedFilter, yesNoKey, assign, type PanelField, type PanelState, type PanelValue, type Preset, byTerm, clearLinked, noteOf } from './logic.ts';
import './styles.css';
import { FilterSheet, useSheet } from '../filter-sheet/web.tsx';

export function presetLabel(ctx: RenderCtx, p: Preset): string {
  if (typeof p === 'string') return ctx.s(`filter.span.${p}`, p);
  return interpolate(ctx.s(`filter.panel.${p.span}`, p.span === 'last_days' ? 'Last {n} days' : 'Next {n} days'), { n: String(p.n) });
}

/** `target`, `others`: the list the panel filters and the panel's filter besides this field (a `values` widget's). */
type WidgetProps = { f: PanelField; v: PanelValue; set: (v: PanelValue) => void; ctx: RenderCtx; id: string; live?: boolean; target?: string; others?: string };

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

/** The values the list holds in a field, read when the reader opens the widget: tick any of them. */
function ValuesWidget({ f, fm, meta, v, set, ctx, id, target, others }: WidgetProps & { fm: FieldMeta; meta: EntityMeta }) {
  const [open, setOpen] = useState(false);
  const [find, setFind] = useState('');
  const chosen = v.values ?? [];
  const r = useValuesInUse(ctx, target, f.field, others ?? '', open, find);
  const name = f.label ?? fm.label ?? f.field;
  const choices = valueChoices(fm, meta, r.items, chosen, r.known, ctx.s('filter.values.unnamed', 'Chosen earlier'), ctx.s('filter.panel.unnamed', 'A record not found'));
  const note = valuesNote(ctx, r);
  return (
    <details className="fp-field fp-values" data-field={f.field} data-kind="values" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <span aria-hidden="true" className="fp-chevron" />
        {name}
        {chosen.length > 0 && <span className="badge">{countText(ctx, 'filter.values.count', chosen.length, '{n} chosen')}</span>}
      </summary>
      {open && (
        <div role="group" aria-label={name} className="fp-choices">
          {findable(fm, meta) && <input id={id} type="search" aria-label={`${name}: ${ctx.s('filter.values.find', 'Search')}`} placeholder={ctx.s('filter.values.find', 'Search')} value={find} onChange={(e) => setFind(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()} />}
          {choices.map((o) => (
            <label key={o.value}>
              <input type="checkbox" checked={chosen.includes(o.value)} onChange={() => set({ values: chosen.includes(o.value) ? chosen.filter((x) => x !== o.value) : [...chosen, o.value] })} />
              <span>{o.label}</span>
              {o.count !== null && <span className="fp-count">{o.count}</span>}
            </label>
          ))}
          <p role="status">{note}</p>
          {r.more && !r.loading && (
            <button type="button" className="btn" onClick={r.next}>
              {ctx.s('filter.values.more', 'Show more')}
            </button>
          )}
        </div>
      )}
    </details>
  );
}

function Widget({ f, v, set, ctx, id, meta, live, entity, target, others, by }: WidgetProps & { meta: any; entity?: string; by?: Term | null }) {
  const fm = shown(f, meta);
  const rows = useOptions(f, ctx);
  const need = !!fm && readsValues(f, fm, meta, !!by);
  const { read, held: holding, failed } = useServedValues(ctx, entity, f, need, held(v), by, fm?.ref ?? null);
  // a linked filter whose parent holds a value offers only what it holds until its narrowed choices are read, never the
  // whole list, and when they could not be read; it says which (review #454)
  // so does any filter whose choices could not be read and which has none of its own (#251): "Any" would be untrue
  const narrowing = need && read === null && (!!by || (failed && !!fm && !optionsOf(f, fm, meta, rows).length));
  if (!fm) return null;
  const name = f.label ?? fm.label ?? f.field;
  switch (f.kind) {
    case 'chips': {
      const opts = optionsOf(f, fm, meta, rows, narrowing ? holding : read, held(v));
      const note = noteOf(ctx, narrowing, failed, !opts.length && !!by && !!f.served?.by);
      // under its parent's value a linked filter may have nothing left: it says so rather than vanish
      if (!opts.length && !note) return null;
      const values = v.values ?? [];
      const said = [f.op === 'not_in' ? `${id}-out` : '', note ? `${id}-note` : ''].filter(Boolean).join(' ');
      return (
        <fieldset className="fp-field" data-field={f.field} data-kind="chips" aria-describedby={said || undefined}>
          <legend>{name}</legend>
          {note && (
            <p className="meta" id={`${id}-note`}>
              {note}
            </p>
          )}
          {f.op === 'not_in' && (
            <p className="meta" id={`${id}-out`}>
              {ctx.s('filter.panel.not_in', 'The chosen ones are left out.')}
            </p>
          )}
          <div className="chips">
            {opts.map((o) => (
              <Toggle key={o.value} on={values.includes(o.value)} label={o.label} onClick={() => set({ values: values.includes(o.value) ? values.filter((x) => x !== o.value) : [...values, o.value] })} />
            ))}
          </div>
        </fieldset>
      );
    }
    case 'ref': {
      const opts = optionsOf(f, fm, meta, rows, narrowing ? holding : read, held(v));
      const note = noteOf(ctx, narrowing, failed, !opts.length && !!by && !!f.served?.by);
      return (
        <div className="fp-field" data-field={f.field} data-kind="ref">
          <label htmlFor={id}>{name}</label>
          <select id={id} value={v.value ?? ''} onChange={(e) => set({ value: e.target.value })} aria-describedby={note ? `${id}-note` : undefined}>
            <option value="">{ctx.s('filter.any', 'Any')}</option>
            {opts.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
          {note && (
            <p className="meta" id={`${id}-note`}>
              {note}
            </p>
          )}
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
    case 'values':
      return <ValuesWidget f={f} fm={fm} meta={meta} v={v} set={set} ctx={ctx} id={id} target={target} others={others} />;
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
  const { metas: linked, settled } = useLinkedMetas(ctx, fields);
  const entity = targetEntity(ctx, targets[0]);
  // k-filter-ui: what the panel starts with and Reset returns to, the defaults of the agency's filters
  const typesKnown = !!meta && settled;
  // a filter that is not drawn (its field, operator or values the panel cannot show) does not filter the list either
  const start = useMemo(() => (typesKnown ? startOf(fields.filter((f) => !!shown(f, metaFor(f, meta, linked)))) : {}), [p.fields, typesKnown]);
  const hasStart = Object.keys(start).length > 0;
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
    // a filter set from outside (a saved view, none) keeps the locked ones: they are put back and sent again
    if (s && started.current) lockIn(s);
    if (!s && started.current) lockOutside(parse(current));
  }, [current]);
  const typeOf = (name: string) => {
    const f = fields.find((x) => x.field === name);
    return wireType(fieldOf(f ? metaFor(f, meta, linked) : meta, f ? servedName(f) : name));
  };
  // The defaults apply on first open, once the fields' types are known; a filter the page already holds (kept for
  // this screen, a saved view, an address) stays.
  const started = useRef(false);
  const hasLocked = fields.some((f) => f.locked && start[f.field]);
  useEffect(() => {
    if (started.current || !hasStart || !typesKnown) return;
    started.current = true;
    if (!current) return emit(start);
    // a filter the page already holds (kept for this screen, an address) keeps it, with the locked ones put in
    let parsed: unknown;
    try {
      parsed = JSON.parse(current);
    } catch {}
    const s = stateOf(fields, parsed);
    if (s) lockIn(s);
    else lockOutside(parsed);
  }, [typesKnown, hasStart]);
  /** Sends a filter set from outside, which the panel cannot show, with the locked filters' terms put in. */
  function lockOutside(base: unknown) {
    if (!hasLocked) return;
    const f = withLockedFilter(base, filterOf(fields, withLocked(fields, {}, start), typeOf));
    if (!f) return;
    const json = JSON.stringify(f);
    setEmitted(json);
    for (const t of targets) ctx.setState?.(stateKey.filter(t), json);
  }
  /** Sends `s` with its locked filters put back, when that changes what it sends. */
  function lockIn(s: PanelState) {
    if (!hasLocked) return;
    const m = withLocked(fields, s, start);
    if (JSON.stringify(filterOf(fields, m, typeOf)) !== JSON.stringify(filterOf(fields, s, typeOf))) emit(m);
  }
  if (!targets.length || (ctx.api as RecordsApi).kind !== 'records' || !fields.length) return null;
  function emit(sent: PanelState) {
    // typed words are kept as typed while a sheet is open; applied, they are trimmed, as the filter sent is
    const next: PanelState = withLocked(fields, Object.fromEntries(Object.entries(sent).map(([k, v]) => [k, v.value === undefined ? v : { ...v, value: v.value.trim() }])), start);
    setPanel(next);
    const f = filterOf(fields, next, typeOf);
    const json = f ? JSON.stringify(f) : '';
    setEmitted(json);
    setCustom(false);
    for (const t of targets) ctx.setState?.(stateKey.filter(t), json || null);
  }
  // in the sheet a widget changes the draft only; closing the sheet applies it
  const change = (next: PanelState) => {
    if (!sheet) return emit(next);
    touched.current = true;
    setPanel(withLocked(fields, next, start));
  };
  const title: string = p.title ?? ctx.s('filter.title', 'Filters');
  const n = activeCount(fields, state, typeOf);
  // Fields past `more_after` fold behind "More filters" (open while one of them holds a value).
  const { main, more } = splitMore(fields.map((f, i) => ({ f, i })), p.more_after);
  const widget = ({ f, i }: { f: PanelField; i: number }) => {
    const w = <Widget key={`${f.field}-${i}`} f={f} v={state[f.field] ?? {}} meta={metaFor(f, meta, linked)} target={targets[0]} others={besides(fields, state, f.field, typeOf)} entity={entity} by={byTerm(f, fields, state, typeOf)} ctx={ctx} id={`${node.id}-${i}`} live={sheet} set={(v) => change(clearLinked(fields, state, { ...state, [f.field]: assign(state[f.field], v) }, typeOf, start))} />;
    if (!f.locked || !start[f.field]) return w;
    // a locked filter shows its value, fixed: its controls cannot change it (not a wall: ADR 039 decision 8)
    return (
      <div key={`${f.field}-${i}`} className="fp-locked" data-locked={f.field}>
        <fieldset disabled className="fp-lock" aria-describedby={`${node.id}-${i}-locked`}>
          {w}
        </fieldset>
        <p className="meta" id={`${node.id}-${i}-locked`}>
          {ctx.s('filter.panel.locked', 'Fixed')}
        </p>
      </div>
    );
  };
  const nMore = activeCount(more.map((x) => x.f), state, typeOf);
  // Clear empties the panel; with defaults it is Reset, back to them (a locked one never moves)
  const startFilter = JSON.stringify(filterOf(fields, start, typeOf));
  const moved = hasStart ? JSON.stringify(filterOf(fields, state, typeOf)) !== startFilter : n > 0;
  const resetLabel = hasStart ? ctx.s('filter.panel.reset', 'Reset') : ctx.s('filter.clear', 'Clear');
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
      {!sheet && (moved || custom) && (
        <button type="button" className="btn" onClick={() => emit(start)}>
          {resetLabel}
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
        labels={{ apply: ctx.s('filter.apply', 'Apply'), reset: resetLabel, dismiss: ctx.s('filter.sheet.dismiss', 'Hide filters') }}
        apply={applySheet}
        reset={() => {
          touched.current = true;
          setPanel(start);
          setCustom(false);
        }}
        canReset={moved || custom}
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
