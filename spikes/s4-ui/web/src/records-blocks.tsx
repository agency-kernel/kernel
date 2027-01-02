// Records-API versions of the table, detail, form and tile blocks, and the drawer region. Entity-agnostic: field
// labels, option labels, rules and row flags come from the entity metadata and the API; layout and wording come
// from the screen document. Used when the tenant's data door is the records API.
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { DocAction, DocNode } from '@s4/schema';
import { actionOffered, tableFilterControl, activeFilters, breaksAnywhere, cardBadgeFormat, cardBadgeIcons, cardFieldFormat, celBool, detailSubtitle, columnFor, columnValue, createPreview, DEFAULT_SPANS, formFieldMeta, tenantDetail, changedOwn, savedOver, tenantForm, formWrite, sentBody, describedIds, fieldHelp, drawnValues, shownFields, undrawn, shutFields, savedAsIs, unanswered, writeFields, type FieldState, hiddenFields, sentFields, requiredIf, formKey, formValues, refusalParams, visibleRefusals, writeBody, type PreviewState, type WriteOutcome, draftOf, emptyTerm, evalArgs, fieldLabel, fieldOf, filterOf, formatValue, getPath, countText, interpolate, SPANS_WITH_N, sortParam, stateKey, tableFilter, viewSort, type Draft, type DraftTerm, type EntityMeta, type FieldMeta, type FormatOptions, type RecordsApi, type Row, type SavedView, type StepConfig, displayOf, createLocked, domId, repeatItem, savedText, type OnceWrite } from '@s4/runtime';
import { cardColumns, tenantTable } from '@s4/runtime';
import { captionText, exportName } from '@s4/runtime';
import { NumberedPager } from './pager.tsx';
import { bindingArgs, bindingQuery, drawerWording, toHash, useBinding, useFormRules, useHoldPopups, usePicture, useRestedSearch, useTaken, useToldValues, useWordedMeta, withRoom, WordedBy, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { keptOptions, keptSave, sameAsKept, type KeptForm } from '@s4/runtime';
import { cardAccent, cardTones, CellFrame, columnFormat, Formatted, formatOptions, secondLine, tileAccent, tileTone } from './formats.tsx';
import { addressKey, avatarOf, filterTargets, markTyped, plainNames, isZoneField, pageAtSize, pageSizes, withDeviceZone, decimalScale, decimalText, previousFilter, relabelMeta, rememberKey, shortenHint, toneCssVar, toneOf, trend, followHint } from '@s4/runtime';
import { ListSearch } from './blocks/search-chips.tsx';
import { trendText } from './blocks/timeframe/logic.ts';
import { targetNode } from './blocks/filter-panel/logic.ts';
import { Icon } from './icons.tsx';
import { FormSection, InlinePanel } from './blocks/form-section/web.tsx';
import { ModalDrawer } from './blocks/overlay/web.tsx';
import { fieldSpan } from './blocks/form-section/logic.ts';
import { DetailSection } from './sections.tsx';
import { HUNDREDTHS_WIDGET, MINUTES_WIDGET, MONEY_CENTS_WIDGET, SEGMENTED_WIDGET } from '@s4/schema';
import { segmentedFits } from './blocks/segmented/logic.ts';
import { Segmented } from './blocks/segmented/web.tsx';
import { LinkFrom } from './link-from.tsx';
import { hintLink, hintSection, TileHint, useTileHint } from './blocks/tile/hint.tsx';
import { MinutesInput } from './inputs/minutes.tsx';
import { ZoneInput } from './inputs/zone.tsx';
import { ScaledInput } from './inputs/scaled.tsx';
import { YesNoInput } from './inputs/yes-no.tsx';
import { yesNoValues } from './inputs/yes-no-logic.ts';
import { DecimalInput } from './inputs/decimal.tsx';
import { fileOf, fileText, pickedName } from '@s4/runtime';
import { ConfirmDialog } from './blocks/confirm/web.tsx';
import { MultiPicker } from './multi-picker.tsx';
import { cardsAt, hideOrder, keptLayout, layoutKey, podiumOf, rankField, ranks } from './blocks/table/logic.ts';
import { useColumnFit } from './blocks/table/fit.ts';
import './blocks/list-tools/styles.css';
import { listLook } from '@s4/runtime';
import { RowDetail, RowDetailToggle } from './blocks/row-detail/web.tsx';
import { LookupInput } from './blocks/picker/lookup.tsx';
import { clearable, edited, filledBy, missingWords, newEdit, optionText, otherAsked, otherOf, pickerArgs, sourceOf } from './blocks/picker/logic.ts';
import { useAdded, useOnlyOption } from './blocks/picker/hooks.ts';
import { pickerHint } from './blocks/picker/hint.ts';
import { BlockState, ErrorState } from './block-state.tsx';
import { REPEAT_ITEM } from '@s4/schema';
import { selectionScope, useSelection } from './blocks/bulk-bar/hooks.ts';
import { RowActionsMenu } from './blocks/table-limits/web.tsx';
import { splitActions } from './blocks/table-limits/overflow.ts';

const api = (ctx: RenderCtx) => ctx.api as RecordsApi;

/** Metadata of the entity a query reads (labels, options, rules). */
export function useMeta(ctx: RenderCtx, query: string | undefined, entity?: string): EntityMeta | null {
  const t = (ctx.api as any).kind === 'records' ? (ctx.api as any) : null;
  const ent = entity ?? (query ? (t?.queries?.[query]?.entity ?? queryEntity(ctx, query)) : undefined);
  const [m, setM] = useState<EntityMeta | null>(null);
  useEffect(() => {
    if (t && ent) t.meta(ent).then(setM);
    // a refused meta is not kept: the page's Retry (ctx.tick) asks again; a kept one costs no request (rev6 #223)
  }, [ent, ctx.tick]);
  // G-PCL-16: in a drawer, the values of the entity its opening list shows read as that list words them
  return useWordedMeta(m, ent);
}
/** Whether the metadata of a query's entity was asked for and answered, given or refused. */
function useMetaAsked(ctx: RenderCtx, query: string | undefined): boolean {
  const ent = query ? queryEntity(ctx, query) : undefined;
  const [asked, setAsked] = useState(false);
  useEffect(() => {
    if (ent && ctx.api.kind === 'records') void (ctx.api as RecordsApi).meta(ent).then(() => setAsked(true));
  }, [ent]);
  return asked || !ent || ctx.api.kind !== 'records';
}
function queryEntity(ctx: RenderCtx, q: string): string | undefined {
  return ((ctx.api as any).queries ?? {})[q]?.entity;
}

function display(meta: EntityMeta | null, field: string, v: unknown, format: string | undefined, locale: string, o: FormatOptions = {}): string {
  const f = meta?.fields.find((x) => x.name === field);
  const optionLabel = (x: unknown) => f?.options.find((o) => o.value === x)?.label ?? formatValue(x, undefined, locale);
  // several options (`multiple`): their labels, in the order chosen
  if (f && f.options.length && Array.isArray(v)) return v.length ? v.map(optionLabel).join(', ') : '—';
  if (f && f.options.length) return optionLabel(v);
  if (meta?.status_field === field) return meta.states.find((s) => s.value === v)?.label ?? String(v ?? '—');
  // a decimal in its own digits, grouped in the locale (x-decimal-ui), unless a format is asked for
  if (f?.type === 'decimal' && !format) return decimalText(v, locale, decimalScale(f.rules)) ?? formatValue(v, format, locale, o);
  // a file (ADR 031): its name and size, never its digest
  if (f?.type === 'file') return fileText(v, locale) ?? formatValue(null, format, locale, o);
  return formatValue(v, format, locale, o);
}

/** A field's value in one line of text, as a card shows it: an option by its label, a date in the reader's language. */
export function fieldText(ctx: RenderCtx, meta: EntityMeta | null, field: string, v: unknown): string {
  return display(meta, field, v, cardFieldFormat(field, undefined, meta), ctx.locale, formatOptions(ctx));
}

/** The picture field's value as the reader last set it here (k-person-picture), on the record as it was read then;
 *  once the block shows another record, or reads this one again, the record's own. */
function localFile(files: { row: Row | undefined; values: Record<string, unknown> }, row: Row, field: string): unknown {
  return files.row === row && field in files.values ? files.values[field] : getPath(row, field);
}

/** A record's picture before its title (k-person-picture): the image of its picture field, read with the caller's
 *  token; without one, while it loads, or when its read is refused, the name's initials. Decoration: the name follows. */
function Picture({ ctx, meta, row, field, value, name }: { ctx: RenderCtx; meta: EntityMeta | null; row: Row; field: string; value: unknown; name: string }) {
  const src = usePicture(api(ctx), meta?.entity ?? '', String(row.id), field, value);
  // An image the page cannot draw (blocked, or no image after all) gives way to the initials too.
  const [broken, setBroken] = useState<string | null>(null);
  if (src && broken !== src) return <img className="avatar avatar-picture" data-picture={field} src={src} alt="" onError={() => setBroken(src)} />;
  const a = avatarOf(name, ctx.locale);
  return a ? (
    <span className="avatar avatar-large" data-picture={field} data-initials aria-hidden="true" data-tone={a.tone} style={{ color: toneCssVar(a.tone) }}>
      {a.initials}
    </span>
  ) : null;
}

/** A file field on a record's detail (ADR 031): its name and size, a download (the bytes fetched with the caller's
 *  headers, then saved as the name), and for a caller who may edit the record an upload (or replace) and a removal.
 *  The server decides every one of them again; a refusal, or a network failure, is said in the field. Keyed by the
 *  record and the file's digest where it is drawn, so another record (or a file changed elsewhere) starts afresh. */
function FileField({ ctx, meta, row, field, changed }: { ctx: RenderCtx; meta: EntityMeta | null; row: Row; field: string; changed?: (v: unknown) => void }) {
  const [value, set] = useState<unknown>(getPath(row, field));
  const setValue = (v: unknown) => {
    set(v);
    changed?.(v);
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const entity = meta?.entity ?? '';
  const id = String(row.id);
  const may = row.can?.[`${entity}.update`] === true;
  const file = fileOf(value);
  const refused = (e: { code: string; params: Record<string, string> }) => setError(reasonText(ctx, meta, e.code, e.params));
  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch {
      setError(ctx.s('file.failed'));
    } finally {
      setBusy(false);
    }
  };
  const download = () =>
    run(async () => {
      const r = await api(ctx).getFile(entity, id, field);
      if (!r.ok) return refused(r.error);
      const url = URL.createObjectURL(r.blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = file?.name ?? field;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 0);
    });
  const upload = (picked: File | undefined) =>
    picked &&
    run(async () => {
      const r = await api(ctx).putFile(entity, id, field, picked, picked.name);
      if (!r.ok) return refused(r.error);
      setValue(r.file);
    });
  const remove = () =>
    run(async () => {
      const r = await api(ctx).deleteFile(entity, id, field);
      if (!r.ok) return refused(r.error ?? { code: 'internal.error', params: {} });
      setValue(null);
    });
  const inputId = `file-${id}-${field}`;
  return (
    <span className="file-field" data-file={field} aria-busy={busy || undefined}>
      <span className="file-name">{display(meta, field, value, undefined, ctx.locale)}</span>
      {file && (
        <button type="button" className="btn" disabled={busy} onClick={download}>
          {ctx.s('file.download')}
        </button>
      )}
      {may && (
        <>
          {/* in the tab order, drawn as its label: a hidden input takes no focus */}
          <input
            id={inputId}
            type="file"
            className="visually-hidden"
            disabled={busy}
            onChange={(e) => {
              const picked = e.target.files?.[0];
              // the same file picked again after a removal fires a change
              e.target.value = '';
              upload(picked);
            }}
          />
          <label className="btn" htmlFor={inputId}>
            {ctx.s(file ? 'file.replace' : 'file.upload')}
          </label>
          {file && (
            <button type="button" className="btn" disabled={busy} onClick={remove}>
              {ctx.s('file.remove')}
            </button>
          )}
        </>
      )}
      {error && <span role="alert">{error}</span>}
    </span>
  );
}
/** A cell or field: the display text (option and state labels included) drawn in its format. */
export function Cell({ ctx, meta, row, field, col, format, tones, icons, steps, zone, inLink }: { ctx: RenderCtx; meta: EntityMeta | null; row: Row; field: string; col?: unknown; format?: string; tones?: unknown; icons?: unknown; steps?: readonly StepConfig[]; zone?: string; inLink?: boolean }) {
  const v = col === undefined ? getPath(row, field) : columnValue(row, col);
  return <Formatted v={v} format={format} ctx={ctx} tones={tones} icons={icons} steps={steps} zone={zone} inLink={inLink} text={display(meta, field, v, format, ctx.locale, formatOptions(ctx, tones, zone, steps))} />;
}
/** The zone a block's `zone_field` names on a row, if any. */
const zoneOf = (p: any, row: Row | undefined) => (p.zone_field && row?.[p.zone_field] ? String(row[p.zone_field]) : undefined);
/** A field's label: the block's own, else the entity's. */
export { label as recordFieldLabel };
const label = (ctx: RenderCtx, meta: EntityMeta | null, c: any) =>
  typeof c === 'object' && c.label ? c.label : (meta?.fields.find((f) => f.name === fieldOf(c))?.label ?? fieldLabel(ctx.doc.strings, fieldOf(c)));

function useDebounced<T>(v: T, ms: number): T {
  const [d, setD] = useState(v);
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms);
    return () => clearTimeout(t);
  }, [v, ms]);
  return d;
}

function scopeArgs(args: Record<string, string> | undefined, ctx: RenderCtx, row?: Row) {
  return evalArgs(args, { ...ctx.scope, row });
}

/** Why a command of a row is not offered now: the row's state, labelled from the metadata. */
function unavailable(ctx: RenderCtx, meta: EntityMeta | null | undefined, row: Row): string {
  const f = meta?.status_field;
  const st = f ? row[f] : undefined;
  if (st === undefined || st === null) return ctx.s('action.unavailable', 'Not available');
  return interpolate(ctx.s('action.unavailable_in', 'Not possible while {state}'), { state: meta!.states.find((s) => s.value === st)?.label ?? String(st) });
}

/** A command button; with `input`, asks one value (select over a query) before running; with `form`, opens the
 *  form that asks the command's inputs. Disabled with the reason when the row's flag says no. */
/** Whether a row shows an action: its `show_if` (if any) holds, and a command the row refuses is not one that hides
 *  then (`when_unavailable: hide`, G-PCL-3). */
export const shownFor = (a: { show_if?: string; command?: string; when_unavailable?: string }, ctx: RenderCtx, row: Row) => (!a.show_if || celBool(a.show_if, { ...ctx.scope, row })) && actionOffered(a, row);

/** A row action's look: an icon-only button (its label as the accessible name) when it names a known icon, its icon
 *  and border in the action's tone (iconButton.* when none); the text button otherwise. */
export function actionLook(a: { icon?: string; tone?: string; label?: string }, base: string, named = false): { className: string; style?: Record<string, string>; 'aria-label'?: string; title?: string; data?: { 'data-tone'?: string }; body: ReactNode } {
  const icon = a.icon ? <Icon name={a.icon} /> : null;
  if (!icon) return { className: base, body: a.label };
  const tone = a.tone ? toneOf(a.tone) : undefined;
  // in a menu (`named`) the icon stands before its words
  if (named) return { className: base, style: tone ? { color: toneCssVar(tone) } : undefined, data: tone ? { 'data-tone': tone } : {}, body: <>{icon} {a.label}</> };
  return {
    className: `${base} icon-btn`,
    style: tone ? { color: toneCssVar(tone), borderColor: toneCssVar(tone) } : undefined,
    'aria-label': a.label,
    title: a.label,
    data: tone ? { 'data-tone': tone } : {},
    body: icon,
  };
}

export function RowAction({ a, ctx, row, meta, named }: { a: any; ctx: RenderCtx; row: Row; meta?: EntityMeta | null; named?: boolean }) {
  const [open, setOpen] = useState(false);
  const [asking, setAsking] = useState(false);
  const [val, setVal] = useState('');
  const enabled = row.can?.[a.command] === true;
  const opts = useBinding({}, ctx, {}, open && a.input ? a.input.query : undefined).res.rows;
  // a presentation rule on the action (`show_if`, over the row and the page scope); the server still decides the run
  if (!shownFor(a, ctx, row)) return null;
  const why = enabled ? null : unavailable(ctx, meta, row);
  const whyId = `why-${a.command}-${row.id}`.replace(/[^a-zA-Z0-9_-]/g, '-');
  // a link the server gives for the row (a session's join link): offered only when it answers
  if (a.kind === 'link_from') return <LinkFrom a={a} ctx={ctx} row={row} />;
  const look = actionLook(a, a.confirm?.danger && !a.icon ? 'btn danger' : 'btn', named);
  // a form on a route (a call's dialog): the server decides the row when the form posts
  if (a.kind === 'route')
    return (
      <a className={look.className} style={look.style} aria-label={look['aria-label']} title={look.title} {...look.data} data-call={a.call} href={toHash(a.route, scopeArgs(a.args, ctx, row))}>
        {look.body}
      </a>
    );
  if (a.form)
    return (
      <span className="row-action">
        <button
          type="button"
          className={look.className}
          style={look.style}
          aria-label={look['aria-label']}
          title={look.title}
          {...look.data}
          aria-disabled={enabled ? undefined : true}
          aria-describedby={why ? whyId : undefined}
          data-command={a.command}
          onClick={() => enabled && ctx.navigate(a.form.route, scopeArgs(a.form.args, ctx, row))}
        >
          {look.body}
        </button>
        {why && (
          <span id={whyId} className="why">
            {why}
          </span>
        )}
      </span>
    );
  if (!a.input || !open)
    return (
      <>
        <button
          type="button"
          className={look.className}
          style={look.style}
          aria-label={look['aria-label']}
          title={look.title}
          {...look.data}
          aria-disabled={enabled ? undefined : true}
          data-command={a.command}
          onClick={() => {
            if (!enabled) return;
            if (a.input) return setOpen(true);
            // a declared confirmation asks in the app's own dialog (G-UX-2), never the browser's box
            if (a.confirm) return setAsking(true);
            ctx.run(a, { row });
          }}
        >
          {look.body}
        </button>
        {asking && a.confirm && <ConfirmDialog ask={{ text: a.confirm.text, label: a.label, danger: a.confirm.danger }} ctx={ctx} onNo={() => setAsking(false)} onYes={() => (setAsking(false), ctx.run(a, { row }))} />}
      </>
    );
  const id = `in-${a.command}-${row.id}`;
  return (
    <span className="row-input">
      <label htmlFor={id}>{a.input.prompt ?? a.label}</label>
      <select id={id} value={val} onChange={(e) => setVal(e.target.value)}>
        <option value="">—</option>
        {opts.map((o: Row) => (
          <option key={String(o[a.input.value])} value={String(o[a.input.value])}>
            {String(o[a.input.label])}
          </option>
        ))}
      </select>
      <button type="button" className="btn primary" disabled={!val} onClick={() => (setOpen(false), ctx.run(a, { row, input: { [a.input.field]: val } } as any))}>
        {ctx.s('form.submit')}
      </button>
      <button type="button" className="btn" onClick={() => setOpen(false)}>
        {ctx.s('region.close', 'Close')}
      </button>
    </span>
  );
}

/** f-bo-list-tools: the controls a remembered list keeps, as flat strings (`f.<field>` for a filter). */
function keptControls(q: string, filters: Record<string, string>, sort: string, page: number, view: string | null, panel: string, size: string): Record<string, string> {
  // `pf`: the filter a panel, a filter bar or a saved view sets on the list from page state (G-PCW-25)
  const v: Record<string, string> = { q, sort, page: page ? String(page) : '', view: view ?? '', pf: panel, size };
  for (const [k, x] of Object.entries(filters)) if (x) v[`f.${k}`] = x;
  return v;
}
/** The kept filters the list still offers: another one would narrow it with no control showing why. */
const keptFilters = (kept: Record<string, string> | null, offers: { field: string }[] = []) =>
  Object.fromEntries(Object.entries(kept ?? {}).filter(([k]) => offers.some((f) => k === `f.${f.field}`)).map(([k, v]) => [k.slice(2), v]));
const keptPage = (kept: Record<string, string> | null) => {
  const n = Number(kept?.page ?? 0);
  // a page no list has still gives a read the server answers, and the list then goes to its last page
  return Number.isInteger(n) && n > 0 ? Math.min(n, 1_000_000) : 0;
};

// A kept list (`remember: session`) is mounted anew for each key: going from one record to another on the same page
// starts the list from what was kept for that record, its search and its sort, never the last record's (rev8 #57
// NIT 3). While the page reads its record again (after a command, a refresh) the arguments are missing for a moment:
// the last key holds, so the list the reader is using stays mounted (rev8 #82).
// ds-paging-web: and a list whose address changed under it (Back to an earlier view of it, a link to it) is mounted anew
// from that address. An address that names nothing for the list (a row's drawer opened on the page) changes nothing:
// the list stays as it is and writes itself there again.
export function RecordsTable(props: NodeProps) {
  const { node, ctx } = props;
  const args = bindingArgs(node.props, ctx);
  const last = useRef<string | null>(null);
  const prev = last.current;
  if (node.props.remember === 'session' && args !== null) last.current = rememberKey(node.id, args);
  const memKey = last.current;
  // the same list drawn once per item (a repeat) has one name for all of them: none is in the address
  const address = REPEAT_ITEM in ctx.scope ? undefined : ctx.address;
  const at = address?.read(node.id) ?? null;
  // what the list last wrote or read in the address, and how many times it took another one
  const mine = useRef(addressKey(at));
  const turn = useRef(0);
  if (at && addressKey(at) !== mine.current) {
    mine.current = addressKey(at);
    turn.current += 1;
  }
  const write = (v: Record<string, string>) => {
    const now = address?.read(node.id) ?? null;
    // the address moved on (Back pressed again) and this list has not read it yet: it does not write over it
    if (!address || (now && (addressKey(now) !== mine.current || addressKey(now) === addressKey(v)))) return;
    address.write(node.id, v);
    // what the address holds after it: a browser may refuse a change, and the next one writes it
    const got = address.read(node.id);
    if (got) mine.current = addressKey(got);
  };
  // mounted for another record than the one before (not on arrival, not on the same record read again), or another address
  const moved = (prev !== null && memKey !== prev) || turn.current > 0;
  return <TableBody key={`${memKey ?? node.id}#${turn.current}`} {...props} memKey={memKey} moved={moved} at={at} write={write} />;
}
const fromAddress = (v: Record<string, string>): Record<string, string> => ({ ...plainNames(v), page: String(Number(v.page) - 1 || 0) });
const toAddress = (v: Record<string, string>, meta: EntityMeta | null): Record<string, string> => markTyped({ ...v, page: v.page ? String(Number(v.page) + 1) : '' }, meta);

type Kept = { memKey: string | null; moved: boolean; at: Record<string, string> | null; write(v: Record<string, string>): void };
const TableBody = ({ node, ctx, memKey, moved, at, write }: NodeProps & Kept) => {
  // the entity's metadata, worded as this list words its values (G-PCA-21): cells, cards and filters read it
  const entityMeta = useMeta(ctx, node.props.query);
  const meta = useMemo(() => relabelMeta(entityMeta, node.props.option_labels), [entityMeta, node.props.option_labels]);
  const p = useMemo(() => tenantTable(node.props, meta), [node.props, meta]);
  // f-bo-list-tools: a list with `remember: session` starts from what the reader left it at on this page
  // kept per list and per the records it lists: its arguments from the route (a page's record) are in the key, given
  // by KeptTable (none until the record is read: nothing is read or written under the bare list id then)
  // the address first (ds-paging-web), then the session's memory
  const [kept] = useState(() => (at ? fromAddress(at) : memKey ? (ctx.memory?.read(memKey) ?? null) : null));
  const [q, setQ] = useState(kept?.q ?? '');
  const dq = useRestedSearch(q, 300);
  const [filters, setFilters] = useState<Record<string, string>>(() => keptFilters(kept, p.filters));
  // Sort, visible columns and the typed filter may come from page state (filter bar, saved views on this table).
  const [ownSort, setOwnSort] = useState(kept?.sort ?? '');
  const sort = ctx.state?.[stateKey.sort(node.id)] ?? ownSort;
  const setSort = (v: string) => (ctx.setState ? ctx.setState(stateKey.sort(node.id), v) : setOwnSort(v));
  // G-PCW-25: a kept list keeps the filter its panel or filter bar set too (page state, `filter:<list>`). Until the
  // page state holds it again the list reads it as kept, so the first read is the kept list and the kept page stays.
  const filterKey = stateKey.filter(node.id);
  // only a filter a panel or a bar sets is kept (a saved view's alone is not: its picker would not show it)
  const coTargets = useMemo(() => filterTargets(ctx.doc.root, node.id), [ctx.doc.root, node.id]);
  const keepsFilter = coTargets.length > 0;
  const [pendingFilter, setPendingFilter] = useState(() => (keepsFilter ? (kept?.pf ?? '') : ''));
  const pageFilter: string | undefined = ctx.state?.[filterKey] ?? (pendingFilter || undefined);
  useEffect(() => {
    if (pendingFilter && ctx.state?.[filterKey] !== undefined) setPendingFilter('');
  }, [ctx.state?.[filterKey]]);
  // what the list keeps: its own controls and the page's filter on it
  const rememberOf = (q: string, filters: Record<string, string>, sort: string, page: number, view: string | null) => keptControls(q, filters, sort, page, view, keepsFilter ? (pageFilter ?? '') : '', chosenSize);
  // a preset tab's filter (G64) ANDed with the controls'
  const filter = tableFilter(pendingFilter ? { ...ctx.state, [filterKey]: pageFilter ?? '' } : ctx.state, node.id);
  const viewCols = ctx.state?.[stateKey.columns(node.id)];
  const [page, setPage] = useState(() => keptPage(kept));
  // A list declared `collapse: cards` shows cards at the compact size class (a phone; G36), card title from `card`
  // or the first column; the reader's own pick on the view toggle wins. Derived, so a resize needs no remount.
  const [picked, setView] = useState<'table' | 'cards' | null>(kept?.view === 'table' || kept?.view === 'cards' ? kept.view : null);
  const view = picked ?? (cardsAt(p.collapse, p.collapse_at, ctx.doc.key.size_class) ? 'cards' : (p.default_view ?? 'table'));
  // k-user-prefs: a list with a view switch keeps the person's choice with them (on every device), per page and list;
  // the session's own pick (`remember`) wins, then theirs, then the list's default
  const prefKey = p.view_toggle && ctx.api.kind === 'records' ? layoutKey(ctx.doc.route, node.id) : null;
  useEffect(() => {
    if (!prefKey || picked) return;
    let live = true;
    void api(ctx).prefs().then((prefs) => {
      const v = keptLayout(prefs, prefKey);
      if (live && v) setView((now) => now ?? v);
    });
    return () => {
      live = false;
    };
  }, [prefKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const look = listLook(ctx.theme);
  const pickView = (v: 'table' | 'cards') => {
    setView(v);
    if (prefKey) void api(ctx).setPrefs({ [prefKey]: v });
  };
  // ds-paging-web: the reader's page size, else the page's, else the agency's (the entity's meta). The first read waits
  // for the meta, which also holds the largest size, so a list is never read at one size and then at another.
  const [chosenSize, setChosenSize] = useState(kept?.size ?? '');
  const asked = useMetaAsked(ctx, p.query);
  const sizing = !asked;
  const { size, sizes } = pageSizes(p.page_size, entityMeta?.paging, chosenSize);
  const block = useRef<HTMLDivElement>(null);
  /** The pager's move: the list's top comes back into view when the reader scrolled past it. */
  const turnTo = (n: number) => {
    setPage(n);
    if ((block.current?.getBoundingClientRect().top ?? 0) < 0) block.current?.scrollIntoView({ block: 'start' });
  };
  const resize = (n: number) => {
    setChosenSize(String(n));
    setPage(pageAtSize(page, size, n));
  };
  // G-PCC-PW5: a compact toolbar folds the filters behind one button that shows how many are set
  const compact = p.toolbar === 'compact';
  const [filtersOpen, setFiltersOpen] = useState(false);
  const setCount = activeFilters(filters);
  const extra = useMemo(() => {
    const e: Record<string, string> = { offset: String(page * size), limit: String(size) };
    if (dq) e.q = dq;
    if (sort) e.sort = sort;
    if (filter) e.filter = filter;
    for (const [k, v] of Object.entries(filters)) if (v) e[`f.${k}`] = v;
    return e;
  }, [dq, sort, page, size, filters, filter]);
  // A change of the controls goes back to the first page. The first run is the list arriving, not a change; nor is the
  // page state taking the list's kept sort and filter in place of others (`restoring`): its kept page stays.
  const controls = JSON.stringify([dq, sort, filter, filters]);
  const shownControls = useRef(controls);
  // mounted for another record, or at an address: what the page still holds from before gives way to it
  const restoring = useRef((moved || !!at) && (sort !== (kept?.sort ?? '') || (keepsFilter && (pageFilter ?? '') !== (kept?.pf ?? ''))));
  useEffect(() => {
    if (shownControls.current === controls) return;
    if (!restoring.current) setPage(0);
    restoring.current = false;
    shownControls.current = controls;
  }, [controls]);
  // the records it lists changed (the page's next record): from the first page, once the page has read its own data
  const listed = ctx.pageLoading ? null : bindingArgs(p, ctx);
  const listedKey = listed && JSON.stringify(listed);
  const lastListed = useRef(listedKey);
  useEffect(() => {
    if (!listedKey) return;
    if (lastListed.current && lastListed.current !== listedKey) setPage(0);
    lastListed.current = listedKey;
  }, [listedKey]);
  // the kept sort goes to page state where the sort lives there (a filter bar, saved views), and leaves the table's
  // own copy: a saved view or "No view" that clears the page's sort then clears it (rev8 #51)
  useEffect(() => {
    // mounted for another record: the page's sort is that record's kept sort, or none (never the last record's); so at
    // an address, whose sort and filter replace what the page held when it was left
    if ((moved || restoring.current) && ctx.setState) {
      ctx.setState(stateKey.sort(node.id), kept?.sort || null);
      if (keepsFilter) for (const t of coTargets) ctx.setState(stateKey.filter(t), kept?.pf || null);
      setOwnSort('');
      return;
    }
    // G-PCW-25: the kept filter goes back to page state, where the panel and the filter bar show it
    // (to every list its controls target: they read and set one filter)
    if (keepsFilter && kept?.pf && !ctx.state?.[filterKey]) for (const t of coTargets) ctx.setState(stateKey.filter(t), kept.pf);
    if (kept?.sort && ctx.setState && !ctx.state?.[stateKey.sort(node.id)]) {
      ctx.setState(stateKey.sort(node.id), kept.sort);
      setOwnSort('');
    }
  }, []);
  useEffect(() => {
    if (memKey) ctx.memory?.write(memKey, rememberOf(q, filters, sort, page, picked));
  }, [p.remember, memKey, q, JSON.stringify(filters), sort, page, picked, pageFilter, chosenSize]);
  // ds-paging-web: and the address shows them, again after a link dropped them; not while the page still reads what the
  // list depends on or the meta that tells an offered value from a typed one, nor the text while it is typed (`dq`)
  useEffect(() => {
    if (listed && asked) write(toAddress(rememberOf(dq, filters, sort, page, picked), entityMeta));
  }, [ctx, asked, entityMeta, dq, JSON.stringify(filters), sort, page, picked, pageFilter, chosenSize]);
  const read = useBinding(sizing ? { ...p, query: undefined } : p, ctx, extra);
  const { res } = read;
  const loading = read.loading || sizing;
  const failed = !loading && !!res.error;
  const total = res.total ?? res.rows.length;
  // a page past the end (a kept page on a list that shrank since) goes to the last page there is (rev8 #51); only
  // where the server gives the total: a list paged by "more" does not know where it ends
  const known = res.total;
  useEffect(() => {
    if (!loading && !ctx.pageLoading && !res.error && known !== undefined && page > 0 && page * size >= known) setPage(Math.max(0, Math.ceil(known / size) - 1));
  }, [loading, ctx.pageLoading, res, page, size, known]);
  // G47: each row's position, from the list's offset, ties on the ranked field sharing one
  const rankOf = useMemo(() => {
    if (!p.rank) return null;
    const rs = ranks(res.rows as Record<string, unknown>[], rankField(p.rank, sort || undefined), page * size);
    return new Map(res.rows.map((r, i) => [String(r.id), rs[i]]));
  }, [res.rows, p.rank, sort, page, size]);
  const rankCell = (row: Row) => {
    const n = rankOf?.get(String(row.id));
    return n === undefined ? null : (
      <span className="rank" data-rank={n} data-podium={podiumOf(n, p.rank?.podium)}>
        {formatValue(n, 'rank', ctx.locale)}
      </span>
    );
  };
  // A view's columns pick (and order) among the configured ones; unknown names are ignored.
  const cols: any[] = useMemo(() => {
    let wanted: string[] | null = null;
    try {
      wanted = viewCols ? JSON.parse(viewCols) : null;
    } catch {}
    if (!Array.isArray(wanted) || !wanted.length) return p.columns;
    const picked = wanted.map((w) => p.columns.find((c: any) => fieldOf(c) === w)).filter(Boolean);
    return picked.length ? picked : p.columns;
  }, [viewCols, p.columns]);
  // G-RESP-2: while the table is wider than its frame, its lowest-priority columns give way (named in a note)
  // (a look that keeps the name in sight scrolls sideways instead, ds-lists)
  const order = useMemo(() => (look.fixed ? [] : hideOrder(cols)), [cols, look.fixed]);
  const [hiddenCount, fitFrame] = useColumnFit(order, `${cols.map(fieldOf).join(',')}|${res.rows.map((r) => String(r.id)).join(',')}|${view}`);
  const gone = new Set(order.slice(0, hiddenCount));
  const shown = cols.filter((_, i) => !gone.has(i));
  const acts: DocAction[] = p.row_actions ?? [];
  const rowLink = (row: Row) => (p.row_action?.kind === 'route' ? toHash(p.row_action.route, scopeArgs(p.row_action.args, ctx, row)) : null);
  // G-UIK-2: a row's name for its details toggle: its first cell's display text (a pair or a person reads as text)
  // a row's name for its controls: the first cell's text; an empty first cell gives none (the caller then uses the id)
  const rowName = (row: Row) => {
    const v = cols[0] === undefined ? undefined : columnValue(row, cols[0]);
    return v === undefined || v === null || v === '' ? '' : display(meta, fieldOf(cols[0]), v, typeof cols[0] === 'string' ? undefined : cols[0].format, ctx.locale, formatOptions(ctx, undefined, zoneOf(p, row)));
  };
  const cell = (row: Row, c: any, inLink = false) => {
    const main = <Cell ctx={ctx} meta={meta} row={row} field={fieldOf(c)} col={c} format={typeof c === 'string' ? undefined : c.format} {...columnFormat(c)} zone={zoneOf(p, row)} inLink={inLink} />;
    if (typeof c === 'string' || (!c.icon && !c.secondary)) return main;
    const secText = c.secondary ? display(meta, c.secondary, getPath(row, c.secondary), undefined, ctx.locale, formatOptions(ctx, c.secondary_as?.tone_map, zoneOf(p, row))) : undefined;
    // G-UIK-3: a second line in its own format (a pill under the value)
    const sec = secText === undefined ? undefined : secondLine(getPath(row, c.secondary), secText, c.secondary_as, ctx, zoneOf(p, row));
    return (
      <CellFrame icon={c.icon} secondary={sec}>
        {main}
      </CellFrame>
    );
  };
  const cards = view === 'cards';
  // G-UIK-2: rows whose details are open under them
  const [openRows, setOpenRows] = useState<ReadonlySet<string>>(new Set());
  const toggleRow = (id: string) => setOpenRows((s) => (s.has(id) ? new Set([...s].filter((x) => x !== id)) : new Set([...s, id])));
  // G-PCW-5: the rows a bulk bar on the page acts on, picked here
  const sel = useSelection(ctx, node.id, res.rows.map((r) => ({ id: String(r.id), version: r.version, row: r, name: rowName(r) })), selectionScope(dq, filter, filters));
  // a touch-size hit area around the box (--target-min-touch), in the table and on a card
  const pick = (row: Row) => (
    <label className="select-hit">
      <input type="checkbox" data-select={String(row.id)} checked={sel.has(String(row.id))} aria-label={interpolate(ctx.s('table.select_row', 'Select {name}'), { name: rowName(row) || String(row.id) })} onChange={(e) => sel.set(String(row.id), e.target.checked)} />
    </label>
  );
  const detailSpan = shown.length + (rankOf ? 1 : 0) + (acts.length > 0 ? 1 : 0) + (sel.on ? 1 : 0) + 1;
  const [exportError, setExportError] = useState('');
  const doExport = async () => {
    setExportError('');
    // the rows the list shows: its fixed args and the record it is narrowed to (G81) included; nothing while narrowing waits
    const args = bindingArgs(p, ctx, extra);
    if (!args) return;
    const got = await api(ctx).exportFile(p.query, args, p.export?.fields ?? cols.map(fieldOf));
    if (!got.ok) {
      const reason = reasonText(ctx, meta, got.error.code, got.error.params);
      return setExportError(interpolate(ctx.s('table.export_failed', 'The file was not exported. {reason}'), { reason }));
    }
    const blob = got.file;
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = exportName(p.title || ctx.doc.title, ctx.state?.[stateKey.tab(node.id)], new Date());
    a.dataset.export = 'ready';
    document.body.appendChild(a);
    a.click();
    (globalThis as any).__lastExport = await blob.text();
  };
  // the row's actions it shows (`show_if`), the first `row_actions_inline` inline and the rest in its overflow menu (G77)
  const actions = (row: Row) => {
    if (!acts.length) return false;
    const { inline, more } = splitActions<{ a: DocAction; i: number }>(acts.map((a, i) => ({ a, i })).filter(({ a }) => shownFor(a as { show_if?: string; command?: string; when_unavailable?: string }, ctx, row)), look.menu ? 0 : p.row_actions_inline);
    const el = ({ a, i }: { a: DocAction; i: number }) => <RowAction key={i} a={a} ctx={ctx} row={row} meta={meta} named={look.menu} />;
    return (
      <div className="row-actions">
        {inline.map(el)}
        <RowActionsMenu label={look.menu ? `${ctx.s('table.actions')}: ${rowName(row) || String(row.id)}` : ctx.s('table.more_actions', 'More actions')} items={more.map(el)} one={look.menu} />
      </div>
    );
  };
  const filterControls = (p.filters ?? []).map((f: any) => (
    <Filter key={f.field} f={f} meta={meta} ctx={ctx} value={filters[f.field] ?? ''} set={(v) => setFilters({ ...filters, [f.field]: v })} />
  ));
  return (
    <div data-columns={cols.map(fieldOf).join(',')} className={`block table-block records${p.density === 'compact' ? ' dense' : ''}`} data-node={node.id} aria-busy={loading || undefined} ref={block}>
      {p.title && <h2>{p.title}</h2>}
      <div className="toolbar" role="toolbar" aria-label={p.title ?? node.id} data-compact={compact || undefined}>
        {p.search && (
          <ListSearch search={p.search} q={q} setQ={setQ} ctx={ctx} />
        )}
        {!compact && filterControls}
        {compact && (p.filters ?? []).length > 0 && (
          <button
            type="button"
            className="btn icon-btn filters-toggle"
            aria-expanded={filtersOpen}
            aria-controls={filtersOpen ? `${node.id}-filters` : undefined}
            aria-label={setCount ? countText(ctx, 'table.filters_active', setCount, 'Filters, {n} set') : ctx.s('table.filters', 'Filters')}
            onClick={() => setFiltersOpen(!filtersOpen)}
          >
            <Icon name="filter" />
            {setCount > 0 && (
              <span className="count" aria-hidden="true">
                {setCount}
              </span>
            )}
          </button>
        )}
        {p.view_toggle && (
          <div role="group" aria-label={ctx.s('table.view', 'View')}>
            {(['table', 'cards'] as const).map((v) => (
              <button key={v} type="button" className={compact ? 'btn icon-btn' : 'btn'} aria-pressed={view === v} aria-label={compact ? ctx.s(`table.view_${v}`, v) : undefined} onClick={() => pickView(v)}>
                {compact ? <Icon name={v === 'table' ? 'menu' : 'layers'} /> : ctx.s(`table.view_${v}`, v)}
              </button>
            ))}
          </div>
        )}
        {p.export && (
          <button type="button" className={compact ? 'btn icon-btn' : 'btn'} aria-label={compact ? (p.export.label ?? ctx.s('table.export', 'Export CSV')) : undefined} onClick={doExport} disabled={total === 0}>
            {compact ? <Icon name="download" /> : (p.export.label ?? ctx.s('table.export', 'Export CSV'))}
          </button>
        )}
        {p.create && (p.create.call || res.can[p.create.command] !== false) && (
          <a className="btn primary" href={toHash(p.create.route, scopeArgs(p.create.args, ctx))} data-create={p.create.call ?? p.create.command}>
            {p.create.label ?? (p.create.call ? ctx.s(`call.${p.create.call}`, '+') : ctx.s(`command.${p.create.command}`, '+'))}
          </a>
        )}
      </div>
      {exportError && (
        <p role="alert" className="form-error" data-export-error>
          {exportError}
        </p>
      )}
      {compact && filtersOpen && (
        <div id={`${node.id}-filters`} className="filter-fold" role="group" aria-label={ctx.s('table.filters', 'Filters')}>
          {filterControls}
        </div>
      )}
      {/* k-ui-refused-read-no-crash: a list whose read was refused shows its load error with a Retry, never "0 of 0" */}
      {failed && <ErrorState ctx={ctx} error={res.error!} meta={meta} />}
      {p.pager === 'simple' && !failed && <p className="meta" role="status" data-total={total}>
        {interpolate(ctx.s('table.range', '{from}–{to} of {total}'), { from: String(total ? page * size + 1 : 0), to: String(Math.min(total, page * size + res.rows.length)), total: String(total) })}
      </p>}
      {/* the page's own empty label (`empty.label`, localised by the compiler) when it has one, else the generic text;
          above it the page's own icon and title (G-PCL-4), when it gives them */}
      {res.rows.length === 0 && !loading && !failed && (p.empty?.icon || p.empty?.title ? (
        <div className="empty-state" data-empty-state>
          {p.empty.icon && <span className="empty-icon" data-empty-icon={p.empty.icon}><Icon name={p.empty.icon} size={32} /></span>}
          {p.empty.title && <p className="empty-title" data-empty-title>{p.empty.title}</p>}
          <p data-empty>{p.empty.label}</p>
        </div>
      ) : <p data-empty>{p.empty?.label ?? ctx.s('table.empty')}</p>)}
      {!cards && res.rows.length > 0 && gone.size > 0 && (
        <p className="meta tbl-hidden-cols" data-hidden-columns={order.slice(0, hiddenCount).map((i) => fieldOf(cols[i])).join(',')}>
          {interpolate(ctx.s('table.columns_hidden', 'Hidden at this width: {names}'), { names: cols.filter((_, i) => gone.has(i)).map((c) => label(ctx, meta, c)).join(', ') })}
        </p>
      )}
      {!cards && res.rows.length > 0 && (
        <div className="tbl-wrap" ref={fitFrame} data-fixed={look.fixed || undefined} tabIndex={look.fixed ? 0 : undefined} role={look.fixed ? 'region' : undefined} aria-label={look.fixed ? (p.title ?? ctx.doc.title) : undefined}>
          <table className="tbl">
            <thead>
              <tr>
                {sel.on && (
                  <th scope="col" className="col-select">
                    <label className="select-hit">
                      <input type="checkbox" data-select-page checked={sel.all === 'all'} ref={(el) => { if (el) el.indeterminate = sel.all === 'some'; }} aria-label={ctx.s('table.select_page', 'Select the rows on this page')} onChange={(e) => sel.setAll(e.target.checked)} />
                    </label>
                  </th>
                )}
                {p.row_detail && <th scope="col"><span className="row-detail-sr">{p.row_detail.label ?? ctx.s('table.details', 'Details')}</span></th>}
                {rankOf && <th scope="col">{p.rank.label ?? ctx.s('table.rank', 'Rank')}</th>}
                {shown.map((c, i) => {
                  const f = fieldOf(c);
                  const sortable = typeof c === 'object' && c.sort;
                  const dir = sort === f ? 'ascending' : sort === `-${f}` ? 'descending' : 'none';
                  return (
                    <th key={f} scope="col" className={i === 0 ? 'col-name' : undefined} aria-sort={sortable ? dir : undefined}>
                      {sortable ? (
                        <button type="button" className="th-sort" onClick={() => setSort(sort === f ? `-${f}` : f)}>
                          {label(ctx, meta, c)}
                        </button>
                      ) : (
                        label(ctx, meta, c)
                      )}
                    </th>
                  );
                })}
                {acts.length > 0 && <th scope="col" className="col-actions">{ctx.s('table.actions')}</th>}
              </tr>
            </thead>
            <tbody>
              {res.rows.map((row) => (
                <Fragment key={String(row.id)}>
                <tr data-row={String(row.id)} aria-selected={sel.on ? sel.has(String(row.id)) : undefined}>
                  {sel.on && <td className="col-select">{pick(row)}</td>}
                  {p.row_detail && (
                    <td>
                      <RowDetailToggle expanded={openRows.has(String(row.id))} controls={`${node.id}-detail-${row.id}`} label={`${p.row_detail.label ?? ctx.s('table.details', 'Details')}: ${rowName(row) || row.id}`} onToggle={() => toggleRow(String(row.id))} />
                    </td>
                  )}
                  {rankOf && <td>{rankCell(row)}</td>}
                  {shown.map((c, i) => (
                    <td key={fieldOf(c)} className={[i === 0 && 'col-name', breaksAnywhere(columnValue(row, c)) && 'cell-break'].filter(Boolean).join(' ') || undefined}>{i === 0 && rowLink(row) ? <a href={rowLink(row)!}>{cell(row, c, true)}</a> : cell(row, c)}</td>
                  ))}
                  {acts.length > 0 && <td className="col-actions">{actions(row)}</td>}
                </tr>
                {p.row_detail && openRows.has(String(row.id)) && (
                  <tr className="row-detail-row" data-detail-of={String(row.id)}>
                    <td colSpan={detailSpan}>
                      <RowDetail id={`${node.id}-detail-${row.id}`} sections={p.row_detail.sections} fieldLabel={(f) => label(ctx, meta, f)} value={(f) => cell(row, p.columns.find((c: any) => fieldOf(c) === f) ?? f)} />
                    </td>
                  </tr>
                )}
                </Fragment>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {cards && res.rows.length > 0 && (
        <ul className="cards">
          {res.rows.map((row) => {
            const card = p.card ?? { title: fieldOf(cardColumns(cols)[0]), meta: cardColumns(cols).slice(1).map(fieldOf) };
            const href = rowLink(row);
            const title = display(meta, card.title, columnValue(row, columnFor(card.title, p.columns)), cardFieldFormat(card.title, p.columns, meta), ctx.locale, formatOptions(ctx, undefined, zoneOf(p, row)));
            const tones = cardTones(card, p.columns);
            const accent = cardAccent(card.badge ? getPath(row, card.badge) : undefined, tones, ctx);
            return (
              <li key={String(row.id)} className="card" data-row={String(row.id)} data-tone={accent.tone} style={accent.style}>
                <p className="card-title">
                  {sel.on && pick(row)}
                  {rankCell(row)}
                  {href ? <a href={href}>{title}</a> : title}
                </p>
                {card.meta && <p className="meta">{card.meta.map((m: string) => display(meta, m, columnValue(row, columnFor(m, p.columns)), cardFieldFormat(m, p.columns, meta), ctx.locale, formatOptions(ctx, undefined, zoneOf(p, row)))).join(' · ')}</p>}
                {card.badge && <Formatted v={getPath(row, card.badge)} format="pill" ctx={ctx} tones={tones} icons={cardBadgeIcons(card.badge, p.columns)} text={display(meta, card.badge, getPath(row, card.badge), cardBadgeFormat(card.badge, p.columns, meta), ctx.locale, formatOptions(ctx, tones, zoneOf(p, row)))} />}
                {actions(row)}
              </li>
            );
          })}
        </ul>
      )}
      {p.pager !== 'simple' && !failed && !(loading && total === 0) && <NumberedPager ctx={ctx} page={page} size={size} sizes={sizes} shown={res.rows.length} total={total} setPage={turnTo} setSize={resize} />}
      {p.pager === 'simple' && total > size && (
        <nav className="pager" aria-label={ctx.s('table.pages', 'Pages')}>
          <button type="button" className="btn" disabled={page === 0} onClick={() => setPage(page - 1)}>
            {ctx.s('table.prev', 'Previous')}
          </button>
          <button type="button" className="btn" disabled={(page + 1) * size >= total} onClick={() => setPage(page + 1)}>
            {ctx.s('table.next', 'Next')}
          </button>
        </nav>
      )}
    </div>
  );
};

function Filter({ f, meta, ctx, value, set }: { f: any; meta: EntityMeta | null; ctx: RenderCtx; value: string; set: (v: string) => void }) {
  const fm = meta?.fields.find((x) => x.name === f.field);
  const rows = useBinding({}, ctx, {}, f.query).res.rows;
  const options: { value: string; label: string }[] = f.query
    ? rows.map((r: Row) => ({ value: String(r[f.value ?? 'id']), label: String(r[f.option_label ?? 'name']) }))
    : meta?.status_field === f.field
      ? meta!.states
      : (fm?.options ?? []);
  const id = `flt-${f.field}`;
  // G-PCW-24: a field with no choices draws yes/no or a text box (the kernel's operators say which); a list whose
  // metadata names no operators keeps the choices.
  const ops = meta?.list?.operators?.[f.field];
  const ctl = ops ? tableFilterControl(f, options.length, !!fm?.ref, ops) : 'choice';
  const [typed, setTyped] = useState(value);
  useEffect(() => setTyped(value), [value]);
  const yesNo = [
    { value: 'true', label: ctx.s('table.yes', 'Yes') },
    { value: 'false', label: ctx.s('table.no', 'No') },
  ];
  if (ctl === 'text')
    return (
      <span className="filter">
        <label htmlFor={id}>{f.label ?? fm?.label ?? f.field}</label>
        <input id={id} type="search" data-filter-text={f.field} value={typed} onChange={(e) => setTyped(e.target.value)} onBlur={() => typed !== value && set(typed.trim())} onKeyDown={(e) => e.key === 'Enter' && set(typed.trim())} />
      </span>
    );
  return (
    <span className="filter">
      <label htmlFor={id}>{f.label ?? fm?.label ?? f.field}</label>
      <select id={id} value={value} onChange={(e) => set(e.target.value)}>
        <option value="">{ctx.s('table.all', 'All')}</option>
        {(ctl === 'yesno' ? yesNo : options).map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </span>
  );
}

export const RecordsDetail = ({ node, ctx }: NodeProps) => {
  const { res, loading } = useBinding(node.props, ctx);
  const row = res.rows[0];
  const { p, meta } = tenantDetail(node.props as any, useMeta(ctx, node.props.query), row);
  // k-person-picture: a file the reader just uploaded or removed here, so the header's picture follows it
  // (a field name to its value), kept for the record object as read: a record read again (another object) drops it
  const [files, setFiles] = useState<{ row: Row | undefined; values: Record<string, unknown> }>({ row: undefined, values: {} });
  if (!p.query) return null;
  // G37, G-UX-1: a refused or failed read says so (with a retry); one under way says it is loading
  if (res.error) return <div className="block detail" data-node={node.id}><ErrorState ctx={ctx} error={res.error} meta={meta} /></div>;
  if (!row) return loading ? <div className="block detail" data-node={node.id}><BlockState kind="loading" ctx={ctx} /></div> : null;
  const v = (f: any) => <Cell ctx={ctx} meta={meta} row={row} field={fieldOf(f)} col={f} format={typeof f === 'string' ? undefined : f.format} {...columnFormat(f)} zone={zoneOf(p, row)} />;
  const acts = node.actions.filter((a: any) => shownFor(a, ctx, row)).map((a: any, i: number) => (a.kind === 'command' ? <RowAction key={i} a={a} ctx={ctx} row={row} meta={meta} /> : a.kind === 'link_from' ? <LinkFrom key={i} a={a} ctx={ctx} row={row} /> : a.kind === 'link' ? (
      // an outside address (`href`), opened in a new tab as everywhere else, never read as a route
      <a key={i} className="btn" data-link href={a.href} target="_blank" rel="noopener noreferrer">{a.label}</a>
    ) : <a key={i} className="btn" data-call={a.call} href={toHash(a.route, scopeArgs(a.args, ctx, row))}>{a.label}</a>));
  // G-PCA-13: the header under the title, as the mock detail draws it: subtitle fields joined, then the badges as pills
  const subtitle = detailSubtitle(p.subtitle, row, meta, (f, x, fmt) => display(meta, f, x, fmt, ctx.locale, formatOptions(ctx, undefined, zoneOf(p, row))));
  const badges = (p.badges ?? []).filter((b: any) => getPath(row, b.field) != null).map((b: any) => (
    <Formatted key={b.field} v={getPath(row, b.field)} format="pill" ctx={ctx} tones={b.tone_map} text={display(meta, b.field, getPath(row, b.field), undefined, ctx.locale, formatOptions(ctx, b.tone_map, zoneOf(p, row)))} />
  ));
  return (
    <div className="block detail" data-node={node.id} data-record={String(row.id)}>
      {p.picture ? (
        <div className="detail-head">
          <Picture ctx={ctx} meta={meta} row={row} field={p.picture} value={localFile(files, row, p.picture)} name={p.title ? display(meta, fieldOf(p.title), getPath(row, fieldOf(p.title)), undefined, ctx.locale) : ''} />
          {p.title && <h2>{v(p.title)}</h2>}
        </div>
      ) : (
        p.title && <h2>{v(p.title)}</h2>
      )}
      {subtitle && <p className="meta">{subtitle}</p>}
      {badges.length > 0 && <div className="badges">{badges}</div>}
      {(p.sections ?? []).map((s: any) => (
        <DetailSection key={s.label} label={s.label} collapsed={s.collapsed}>
          <div className="fields">
            {s.fields.map((f: any) => (
              <div key={fieldOf(f)} className="field">
                <span className="k">{label(ctx, meta, f)}</span>
                <span className="v">{meta?.fields.find((m) => m.name === fieldOf(f))?.type === 'file' ? <FileField key={`${row.id}:${fileOf(getPath(row, fieldOf(f)))?.sha256 ?? ''}`} ctx={ctx} meta={meta} row={row} field={fieldOf(f)} changed={(x) => setFiles((o) => ({ row, values: { ...(o.row === row ? o.values : {}), [fieldOf(f)]: x } }))} /> : v(f)}</span>
              </div>
            ))}
          </div>
        </DetailSection>
      ))}
      {acts.length > 0 && <div className="row-actions">{acts}</div>}
    </div>
  );
};

/** The generic ref-picker: searches the reference's target through the picker query (a records list of the
 *  target, so the server applies the caller's view to the search) and shows each record by the target's display.
 *  The value is the chosen id; the current choice is shown by the record's stored label.
 *  A people picker (`picker.send`, G16) searches a directory query instead: it shows each person by name and sends
 *  their link field (`actor_id`), never the directory's own id; a person without one is never offered.
 *  A field with a declared source (ADR 035) offers only what fits the form's `values`, and waits for its parents. */
/** `every`: a bulk action's picked rows (G-PCW-57): it offers what fits each of them, and adds nothing to the list. */
export function RefPicker({ m, f, value, values = {}, every, filling = false, other = false, meta, label, set, id, err, ctx, form }: { values?: Record<string, any>; every?: readonly Record<string, unknown>[]; filling?: boolean; other?: boolean; meta?: EntityMeta | null; m: FieldMeta | undefined; f: any; value: any; label?: string; set: (v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean) => void; id: string; err?: string; ctx: RenderCtx; form?: string }) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState(false);
  const send: string | undefined = f.picker.send;
  const target = useMeta(ctx, send ? undefined : f.picker.query);
  const dq = useDebounced(q, 300);
  // What the other rows of a repeat hold is not offered, nor chosen for the person when it is all that is left.
  const taken = useTaken(ctx, form, f);
  const args = withRoom(pickerArgs(sourceOf(m), values, target, dq, every), taken.length, ctx, f.picker.query, target?.paging);
  const read = useBinding({}, ctx, args ?? {}, open && args && !f.picker.multiple ? f.picker.query : undefined);
  // While a source's list loads, the rows held are the old parent's: none is offered.
  const rows = (sourceOf(m) && read.loading ? [] : read.res.rows).filter((r: any) => !taken.includes(String(r.id)));
  const show = (r: any) => optionText(sourceOf(m), target, r, ctx.locale);
  const hint = pickerHint(m, meta, values, q, ctx, every);
  useOnlyOption({ m, query: f.picker.query, target, values, ctx, filling: filling && !f.picker.multiple && !f.picker.distinct_in_repeat }, value, (r) => set(String(r.id), show(r), filledBy(sourceOf(m), target, r), true));
  const added = useAdded({ m, query: f.picker.query, target, values, ctx, filling }, dq === q && !read.loading && !every ? f.picker.create : undefined, q, rows.map(show), (r, text) => (set(String(r.id), text, filledBy(sourceOf(m), target, r)), setOpen(false), setQ('')));
  const list = `${id}-options`;
  // Several references in one field (G79): a list of ids, chosen as chips.
  if (f.picker.multiple) return <MultiPicker m={m} f={f} id={id} ctx={ctx} value={value} err={err} text={show} set={(v) => set(v)} target={target} values={values} filling={filling} meta={meta} />;
  return (
    <div className="ref-picker" data-ref={m?.ref ?? undefined}>
      <input
        id={id}
        role="combobox"
        aria-expanded={open}
        aria-controls={list}
        aria-autocomplete="list"
        aria-invalid={err ? true : undefined}
        aria-describedby={describedIds(id, { help: fieldHelp(f), err })}
        aria-required={m?.required || undefined}
        placeholder={f.picker.placeholder ?? (m?.label ? interpolate(ctx.s('picker.search', 'Search: {label}'), { label: m.label }) : ctx.s('picker.search_plain', 'Search…'))}
        disabled={hint?.waiting || undefined}
        value={open ? q : (label ?? (value ? String(value) : ''))}
        onFocus={() => setOpen(true)}
        onChange={(e) => (setOpen(true), setQ(e.target.value))}
      />
      {/* G-PCC-PICKER-CLEAR: an optional reference that is set, or set to "Other", can be emptied; clearing sends null. */}
      {clearable(m, value, label) && !hint?.waiting && (
        <button
          type="button"
          className="btn icon-btn ref-clear"
          aria-label={interpolate(ctx.s('picker.clear', 'Clear: {label}'), { label: m?.label ?? '' })}
          title={interpolate(ctx.s('picker.clear', 'Clear: {label}'), { label: m?.label ?? '' })}
          onClick={() => (set(null, ''), setQ(''), setOpen(false), document.getElementById(id)?.focus())}
        >
          <Icon name="x" />
        </button>
      )}
      {open && (
        <ul id={list} role="listbox" className="ref-options">
          {rows.flatMap((r) => {
            const sent = send ? (r as any)[send] : r.id;
            if (send && (typeof sent !== 'string' || sent === '')) return [];
            const text = send ? String((r as any).display_name ?? '') : show(r);
            return (
              <li key={String(r.id)} role="option" aria-selected={String(sent) === String(value)}>
                <button type="button" onClick={() => (set(String(sent), text, filledBy(sourceOf(m), target, r as any)), setOpen(false), setQ(''))}>
                  {text}
                </button>
              </li>
            );
          })}
          {added.offer && (
            <li role="option" aria-selected={false}>
              <button type="button" onClick={() => void added.add()}>
                {interpolate(ctx.s('picker.add', 'Add “{label}”'), { label: added.text })}
              </button>
            </li>
          )}
          {other && (
            <li role="option" aria-selected={false}>
              <button type="button" onClick={() => (set(null, ctx.s('picker.other', 'Other')), setOpen(false), setQ(''))}>
                {ctx.s('picker.other', 'Other')}
              </button>
            </li>
          )}
        </ul>
      )}
      {hint && (hint.waiting || open) && <span className="ff-hint">{hint.text}</span>}
      {open && added.note && (
        <span className="ff-hint" role="status">
          {added.note}
        </span>
      )}
    </div>
  );
}

/** Offset of an IANA zone at an instant, in ms (wall clock minus UTC). */
function zoneOffset(ms: number, zone: string): number {
  const p = Object.fromEntries(
    new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
      .formatToParts(new Date(ms))
      .map((x) => [x.type, x.value]),
  );
  return Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute) - (ms - (ms % 60000));
}

/** An instant as a `datetime-local` value (`YYYY-MM-DDTHH:mm`): the wall time in `zone` (the record's own, so the
 *  device zone plays no part), else in the reader's zone. */
function localInput(v: unknown, zone?: string): string {
  if (!v) return '';
  const ms = Date.parse(String(v));
  if (Number.isNaN(ms)) return '';
  if (zone) return new Date(ms + zoneOffset(ms, zone)).toISOString().slice(0, 16);
  const d = new Date(ms);
  const p2 = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}T${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** The UTC instant (RFC 3339) of a `datetime-local` wall time in `zone` (two passes absorb a DST change), else in
 *  the reader's zone. */
function fromLocalInput(local: string, zone?: string): string {
  if (!local) return '';
  if (!zone) return new Date(local).toISOString();
  const guess = Date.parse(`${local}:00Z`);
  const first = guess - zoneOffset(guess, zone);
  return new Date(guess - zoneOffset(first, zone)).toISOString();
}

/** The largest integer range drawn as a scale of choices (a 1–5 rating); a wider one is a number box. */
const SCALE_MAX_STEPS = 11;

function Input({ m, value, set, id, err, hint, f, zone, locale, ctx }: { m: FieldMeta | undefined; value: any; set: (v: any) => void; id: string; err?: string; hint?: boolean; f: any; zone?: string; locale?: string; ctx: RenderCtx }) {
  const common = { id, 'aria-invalid': err ? true : undefined, 'aria-describedby': describedIds(id, { help: fieldHelp(f), hint, err }), 'aria-required': m?.required || undefined };
  const group = { ...common, role: 'group', 'aria-labelledby': `${id}-label` };
  // Several options (`multiple`, a json list): a box per option, and the chosen ones sent as a list, in the
  // options' order (the server refuses a repeated or unknown one at the field).
  if (m?.options.length && m.rules.multiple) {
    const chosen: string[] = Array.isArray(value) ? value.map(String) : [];
    const toggle = (o: string, on: boolean) => set(m.options.map((x) => x.value).filter((x) => (x === o ? on : chosen.includes(x))));
    return (
      <div {...group} className="ff-choices" data-multiple>
        {m.options.map((o) => (
          <label key={o.value} className="ff-choice">
            <input type="checkbox" name={id} value={o.value} checked={chosen.includes(o.value)} onChange={(e) => toggle(o.value, e.target.checked)} />
            {o.label}
          </label>
        ))}
      </div>
    );
  }
  // Yes or no (G-PCW-20): a checkbox, sent as a boolean.
  if (m?.type === 'bool') return <YesNoInput common={common} value={value} nullable={m.nullable} set={set} ctx={ctx} />;
  // Minutes after midnight (G62): a time of day, sent as the integer.
  if (m?.type === 'int' && f?.widget === MINUTES_WIDGET) return <MinutesInput common={common} value={value} set={set} />;
  // Cents or hundredths (G63): a decimal in the reader's locale, sent as the exact integer.
  if (m?.type === 'int' && (f?.widget === MONEY_CENTS_WIDGET || f?.widget === HUNDREDTHS_WIDGET)) return <ScaledInput common={common} value={value} set={set} locale={locale ?? 'en'} money={f.widget === MONEY_CENTS_WIDGET} />;
  // A decimal (x-decimal-ui): entered in the reader's locale, sent as the canonical text at the field's scale.
  if (m?.type === 'decimal' && decimalScale(m.rules) !== null) return <DecimalInput common={common} value={value} set={set} locale={locale ?? 'en'} scale={decimalScale(m.rules)!} />;
  // A bounded integer (`min`, `max`): a scale of choices when short (a 1–5 rating), else a number box; sent as a
  // number, an emptied box as null.
  if (m?.type === 'int') {
    const lo = m.rules.min;
    const hi = m.rules.max;
    if (typeof lo === 'number' && typeof hi === 'number' && hi >= lo && hi - lo < SCALE_MAX_STEPS)
      return (
        <div {...group} className="ff-scale" data-scale={`${lo}-${hi}`}>
          {Array.from({ length: hi - lo + 1 }, (_, i) => lo + i).map((n) => (
            <label key={n} className="ff-choice">
              <input type="radio" name={id} value={n} checked={Number(value) === n && value !== null && value !== ''} onChange={() => set(n)} />
              {n}
            </label>
          ))}
        </div>
      );
    return (
      <input
        {...common}
        type="number"
        step={1}
        min={lo ?? undefined}
        max={hi ?? undefined}
        value={value ?? ''}
        onChange={(e) => set(e.target.value === '' ? null : Number(e.target.value))}
      />
    );
  }
  // B8: a short closed list as a segmented row when the field asks for it (else the select below).
  if (f?.widget === SEGMENTED_WIDGET && segmentedFits(m?.options)) return <Segmented id={id} labelledBy={`${id}-label`} describedBy={common['aria-describedby']} invalid={!!err} options={m!.options} value={value} nullable={m!.nullable} onChange={set} />;
  if (m?.options.length)
    return (
      <select {...common} value={value ?? ''} onChange={(e) => set(e.target.value)}>
        <option value="">—</option>
        {m.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    );
  if (m?.type === 'date') return <input {...common} type="date" value={value ?? ''} onChange={(e) => set(e.target.value)} />;
  // An instant, entered as a wall time in the record's zone (`zone_field`), else the reader's, and sent as UTC.
  if (m?.type === 'timestamp') return <input {...common} type="datetime-local" value={localInput(value, zone)} onChange={(e) => set(fromLocalInput(e.target.value, zone))} />;
  if (typeof f === 'object' && f.widget === 'textarea') return <textarea {...common} rows={3} value={value ?? ''} onChange={(e) => set(e.target.value)} />;
  if (isZoneField(m)) return <ZoneInput common={common} value={value} set={set} nullable={!!m?.nullable} />;
  return <input {...common} type={m?.rules.format === 'email' ? 'email' : 'text'} value={value ?? ''} onChange={(e) => set(e.target.value)} />;
}

/** A records form: create, edit, or a blueprint command with its declared inputs. As the user edits, the write is
 *  previewed on the server (debounced) and the refusal it would get is shown at the field it names; the form holds no
 *  rule of its own. Submit runs the real write, whose refusal is shown the same way. */
export const RecordsForm = (props: NodeProps) => {
  // One form state per record: the same drawer moved to another record (a link, back/forward) starts afresh, so no
  // edit, changed field or preview of one record is ever saved on another.
  return <RecordForm key={formKey(props.node.props, props.ctx.scope)} {...props} />;
};

const RecordForm = ({ node, ctx }: NodeProps) => {
  const rec = useBinding({ query: node.props.record?.query, args: node.props.record?.args }, ctx);
  const src = rec.res.rows[0];
  // Kept from one draw to the next; the preview below follows `served`, which a record read again does not change.
  const served = useMeta(ctx, undefined, node.props.entity);
  const { p, meta } = useMemo(() => tenantForm(node.props as any, served, src), [node.props, served, src]);
  // Values from the route or the record (`values`, G26): a field the form lays out starts with its value; any other is
  // fixed, sent with every preview and write (a room created under its school, a contact under its organisation).
  // `row.<field>` reads the form's record (the compiler sends the form only to whom may read it).
  const given = formValues(p.values, { ...ctx.scope, row: src });
  const [typedValues, setValues] = useState<Record<string, any>>(() => ({ ...given }));
  /** Labels of references chosen in this form (until saved, the record's stored label is the old one). */
  const [labels, setLabels] = useState<Record<string, string>>({});
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [touched, setTouched] = useState<ReadonlySet<string>>(new Set());
  const [submitted, setSubmitted] = useState(false);
  const [outcome, setOutcome] = useState<WriteOutcome | null>(null);
  const [state, setState] = useState<PreviewState>('idle');
  // k-offline-queue: the last save is kept on this phone, to be sent when the network is back
  const [waiting, setWaiting] = useState(false);
  // and which write that is, with what it sent: a later save replaces it, the same save again sends nothing
  const kept = useRef<{ key: string; body: string } | null>(null);
  const keptForm: KeptForm = {
    kept,
    gone: () => gone.current,
    body: () => bodyOf(latest.current.values),
    retry: () => api(ctx).sendKept?.(),
    waiting: (on) => (setWaiting(on), setSaved(on)),
    refused: (a) => (standsAt('ready'), setOutcome(a), setState('refused')),
    sent: (a, same) => {
      standsAt('made');
      const unchanged = same || createLocked(scope.current, p.mode, stands.current); // nothing is edited in a locked form
      ctx.refresh?.();
      // nothing edited since: saved, as online (its next page, else the form says it is saved); else what was edited
      // since is still to save
      setOutcome(unchanged ? a : null);
      setState(unchanged ? 'ok' : 'idle');
      setSaved(unchanged);
      if (unchanged && p.on_success) return ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, { ...ctx.scope, record: a.record }));
      // the form takes the record's new version, so its next save is not refused as stale
      if (p.mode !== 'create' && a.record?.version !== undefined) {
        latest.current.values = savedOver(latest.current.values, a.record);
        setValues(latest.current.values);
      }
    },
  };
  /** The write went through and nothing changed since (a preview's `ok` saves nothing). */
  const [saved, setSaved] = useState(false);
  /** Where a create stands (`createLocked`): the ref answers a second press before the page is drawn again. */
  const [once, setOnce] = useState<OnceWrite>('ready');
  const stands = useRef<OnceWrite>('ready');
  const standsAt = (w: OnceWrite) => {
    stands.current = w;
    setOnce(w);
  };
  // The latest values and changed fields, kept in step with every edit as it happens. Handlers and effects read
  // these, never a render's copy: on a loaded host an edit can land between a render and its effects (the record
  // arriving, a Save click), and a render's copy would then miss it (finding: input lost under load).
  const latest = useRef(newEdit(given));
  useEffect(() => {
    if (src && loadedFor !== String(src.id)) {
      // What the user already changed wins over the record arriving after it.
      const cur = latest.current;
      const merged = { ...Object.fromEntries(Object.entries(src).filter(([k]) => k !== 'can')), ...Object.fromEntries([...cur.touched].map((k) => [k, cur.values[k]])) };
      cur.values = merged;
      setValues(merged);
      stored.current = src;
      setLoadedFor(String(src.id));
    }
  }, [src]);
  // k-reader-time-zone: once the record and its fields are known, a time zone field it holds none for starts with the
  // device's zone, for the person to save or change; only on their own record (the row's `self_update` flag), never
  // on someone else's, whose zone the device does not know (rev7 kmob #197).
  const zoned = useRef(false);
  useEffect(() => {
    if (p.mode !== 'edit' || !loadedFor || !meta || zoned.current) return;
    if (src?.can?.[`${p.entity}.self_update`] !== true) return;
    zoned.current = true;
    const cur = latest.current;
    const next = withDeviceZone(cur.values, p.layout.flatMap((g: any) => g.fields.map(fieldOf)), meta);
    if (Object.keys(next).some((k) => next[k] !== cur.values[k])) {
      cur.values = next;
      setValues(next);
    }
  }, [loadedFor, meta]);
  const all = p.layout.flatMap((g: any) => g.fields.map(fieldOf)) as string[];
  // G-PCW-20: yes/no fields as booleans, for the rules, the boxes and the write alike.
  const yesNo = (v: Record<string, any>, of = all) => yesNoValues(meta, p, of, v);
  const values = yesNo(typedValues);
  // A command input with `choices` offers the list of the record's value (G66); a create reads the form's own.
  const fm = (n: string) => formFieldMeta(meta, p.command, n, { ...values, ...(src ?? {}) });
  /** The record's own zone for wall-time inputs (`zone_field`, e.g. a session's `time_zone`). */
  const zone = p.zone_field && src?.[p.zone_field] ? String(src[p.zone_field]) : undefined;
  const text = (code: string, params: Record<string, string>) =>
    interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), refusalParams(meta, p.command, params));
  // Policy reachable at all (compile time) and, when editing, this record's own flag from the API (state, rows).
  // G89: a self-edit form (marked by the compiler) is enabled on the row's own flags and sends only the fields they open.
  const write = p.command && ctx.api.decide('command', p.command) ? formWrite(p, src) : null;
  // One form of a repeat (ADR 033): named after its row, and saying whether its own write went through. A create that
  // did is over (`createLocked`): sending it again would make a second record.
  const item = repeatItem(ctx.scope);
  const locked = createLocked(ctx.scope, p.mode, once);
  const enabled = write !== null && !locked;
  const extra = Object.keys(given).filter((k) => !all.includes(k));
  const fixed = yesNo(Object.fromEntries(extra.map((k) => [k, given[k]])), extra);
  // ADR 033: which fields show, are required or read-only for the values at hand; a hidden or a locked one is not sent.
  const rules = useFormRules(meta, { ...values, ...fixed }, api(ctx), p.mode === 'create' ? null : (src ?? {}), p.command, shutFields(p, write, all, src));
  const drawn = drawnValues(values, rules.states);
  // A field whose `show_if` does not hold over the form's values is not drawn, and a create does not send it.
  const hidden = hiddenFields(p.layout, drawn);
  // the other forms of its repeat leave out what this one would leave in its record
  useToldValues(ctx, node.id, { layout: p.layout, mode: p.mode, meta, drawn, hidden, states: rules.states, stored: src });
  /** What the form draws for the values typed: its rules' states and the values. */
  const drawnFor = (typed: Record<string, any>) => {
    const states = rules.of({ ...yesNo(typed), ...fixed });
    const v = drawnValues(yesNo(typed), states);
    return { states, v };
  };
  // What the server holds, for the answers of a self edit: the record as it was read into the form, then as saved.
  const stored = useRef<Record<string, unknown>>({});
  const answersOf = (v: Record<string, unknown>) => ({ values: { ...v, ...fixed }, stored: stored.current });
  const send = async (body: Record<string, unknown>, opts?: { dryRun?: boolean; replaces?: string }) => {
    const { states, v } = drawnFor(latest.current.values);
    const off = hiddenFields(p.layout, v);
    const empty = unanswered(meta, shownFields(all, states).filter((n) => !off.has(n)), states, v);
    const asIs = savedAsIs(p, body, { ...src, ...stored.current, version: latest.current.values.version } as Record<string, any>, empty);
    return asIs ?? api(ctx).command(p.command, evalArgs(p.args, scope.current), body, opts);
  };
  const bodyOf = (typed: Record<string, any>) => {
    const { states, v } = drawnFor(typed);
    const body = writeBody(meta, p.command, p.mode, writeFields(p, write, [...sentFields(p.mode, all, hiddenFields(p.layout, v)), ...Object.keys(fixed)], src, answersOf(v)), { ...v, ...fixed });
    return sentBody(changedOwn(body, p.mode, typed), states);
  };
  const scope = useRef(ctx.scope);
  scope.current = ctx.scope;
  const preview = useMemo(
    () =>
      createPreview<Record<string, unknown>>({
        run: (body) => send(body, { dryRun: true }),
        onState: (st, out) => {
          setState(st);
          if (out) setOutcome(out);
        },
      }),
    [p.command, ctx.api],
  );
  // Armed while mounted. React's StrictMode (development) mounts, unmounts and mounts again with the same memoized
  // preview, so mounting re-arms what unmounting stopped.
  useEffect(() => {
    preview.resume();
    return () => preview.dispose();
  }, [preview]);
  // Gone (another record, another page): an answer still on its way acts on nothing, the page above included.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);
  // Changes made before the record, its flags or the metadata arrived are previewed once they have.
  useEffect(() => {
    if (enabled && meta && latest.current.touched.size > 0) preview.schedule(bodyOf(latest.current.values));
  }, [write !== null, served, loadedFor, rules.known]); // not when a refused create opens again: its reason stays
  const change = (n: string, v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean) => {
    if (createLocked(scope.current, p.mode, stands.current)) return;
    const cur = latest.current;
    // With what the choice fills, and without the choices that depended on it (ADR 035).
    Object.assign(cur, edited(meta, cur, all, n, v, label, filled, auto));
    setValues(cur.values);
    setLabels(cur.labels);
    setTouched(cur.touched);
    setSaved(false);
    setWaiting(false);
    if (enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  // Every refusal of the answer, each at its field (several at one field are joined), the rest at form level.
  const errors: Record<string, string> = {};
  const formErrors: string[] = [];
  const shown = shownFields(all, rules.states).filter((n) => !hidden.has(n));
  for (const r of visibleRefusals(outcome, shown, touched, submitted)) {
    const t = text(r.error.code, r.error.params);
    if (r.field) errors[r.field] = errors[r.field] ? `${errors[r.field]} ${t}` : t;
    else formErrors.push(t);
  }
  // "Other" was chosen: its words are asked for here, the server cannot tell it from no choice at all. Never in a field
  // the form hides.
  const missing = (typed: Record<string, any>, names: Record<string, string>) => {
    const { states, v } = drawnFor(typed);
    const off = hiddenFields(p.layout, v);
    return missingWords(meta, shownFields(all, states).filter((n) => !off.has(n)), v, names);
  };
  if (submitted) for (const k of missing(typedValues, labels)) errors[k] ??= text('field.missing', { field: k });
  useHoldPopups(latest.current.byHand.size > 0 && !saved); // ADR 036: no popup over unsaved input (not the form's own choices)
  const [underway, setSending] = useState(0); // saves on their way: the ring ends with the last
  const sending = underway > 0;
  const submit = async () => {
    if (createLocked(scope.current, p.mode, stands.current)) return;
    preview.supersede(); // the write answers now; a preview still in flight is dropped
    setSubmitted(true);
    if (missing(latest.current.values, latest.current.labels).length) return setState('refused');
    const sent = latest.current.values;
    // k-offline-queue: the save already kept on this phone, unchanged since: there is nothing to send again (before
    // the count of saves on their way, which nothing would take this one off)
    if (sameAsKept(keptForm, bodyOf(sent))) return;
    setState('pending');
    setSending((n) => n + 1);
    standsAt('sending');
    const r = await send(bodyOf(sent), keptOptions(keptForm))
      .catch((e: unknown) => {
        standsAt('ready'); // no answer: whoever typed it may try again
        throw e;
      })
      .finally(() => gone.current || setSending((n) => n - 1));
    if (gone.current) return;
    const editedSince = !createLocked(scope.current, p.mode, stands.current) && JSON.stringify(bodyOf(latest.current.values)) !== JSON.stringify(bodyOf(sent));
    // kept on this phone: a create of a repeat stays as it was sent until its answer (`keptForm`)
    if (keptSave(api(ctx), r, bodyOf(sent), editedSince, keptForm)) return setState('idle');
    standsAt(r.ok ? 'made' : 'ready');
    if (!editedSince) {
      setOutcome(r);
      setState(r.ok ? 'ok' : 'refused');
      setSaved(r.ok);
    }
    if (!r.ok) return;
    stored.current = { ...stored.current, ...bodyOf(sent), ...r.record };
    ctx.refresh?.(); // lists and counts on the page show the write (finding B25)
    if (p.on_success && !editedSince) return ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, { ...ctx.scope, record: r.record }));
    // The form stays: an edit made while the write was on its way is not saved yet, or there is no next page. It takes
    // the record's new version, so the next save is checked against what is now stored, not refused as stale.
    const cur = latest.current;
    if (p.mode !== 'create' && r.record?.version !== undefined) {
      cur.values = savedOver(cur.values, r.record);
      setValues(cur.values);
    }
    // The later edit is previewed again with that version: an answer about the old one (a conflict) is replaced.
    if (editedSince && enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  const title = item && p.item_title ? String(item[p.item_title] ?? '') : (p.title ?? '');
  const status = waiting ? null : savedText(item !== null, saved, touched.size > 0, submitted); // while it waits on this phone, the form says that instead
  const uid = domId(node.id, ctx.scope);
  // G37: an edit form whose record is refused or failed says so. No loading state: the form is usable while its record
  // is on its way and keeps the edits made meanwhile (form-race.spec.ts). A form of a repeat that was read once stays:
  // its save may have put the record out of the reader's sight, and it still says that it is saved.
  if (p.record && rec.res.error && !(item && loadedFor)) return <div className="block form" data-node={node.id}><ErrorState ctx={ctx} error={rec.res.error} meta={meta} /></div>;
  return (
    <form className="block form" aria-label={title || node.id} data-node={node.id} data-preview={state} noValidate onSubmit={(e) => (e.preventDefault(), submit())}>
      {title && <h2>{title}</h2>}
      {waiting && (
        <p role="status" className="form-waiting">
          {ctx.s('form.offline_waiting')}
        </p>
      )}
      {formErrors.length > 0 && (
        <ul role="alert" className="form-error">
          {formErrors.map((t, i) => (
            <li key={i}>{t}</li>
          ))}
        </ul>
      )}
      {p.layout.map((g: any, gi: number) => shownFields(g.fields.map(fieldOf), rules.states).some((n) => !hidden.has(n)) && (
        <FormSection key={gi} g={g}>
          <div className="form-grid" style={{ gridTemplateColumns: `repeat(${g.columns ?? 1}, minmax(0, 1fr))` }}>
            {g.fields.filter((f: any) => !hidden.has(fieldOf(f))).map((f: any) => {
              const n = fieldOf(f);
              const rule = rules.states[n];
              if (rule?.visible === false) return null;
              const id = `${uid}-${n}`;
              const base = fm(n);
              const asked = otherAsked(meta, shown, drawn, labels, n);
              if (asked === false) return null;
              // form@2 `required_if` (G66): marked required while the other field holds its value (the server checks).
              const m = base && (asked || rule?.required || requiredIf(f, drawn)) ? { ...base, required: true, nullable: false } : base;
              const hint = followHint(rule) ?? shortenHint(m, drawn, p.record ? (src ?? {}) : undefined, undrawn(all, hidden, rules.states));
              return (
                <div className="ff" key={n} style={fieldSpan(typeof f === 'object' ? f.span : undefined, g.columns ?? 1) ? { gridColumn: `span ${fieldSpan(f.span, g.columns ?? 1)}` } : undefined}>
                  <label htmlFor={id} id={`${id}-label`} className="ff-label">
                    {/* A command's declared input is labelled from the command's metadata, a field from the entity's. */}
                    {typeof f === 'object' && f.label ? f.label : (m?.label ?? label(ctx, meta, f))}
                    {m?.required ? ' *' : ''}
                  </label>
                  {/* read-only by a form rule: every control inside is disabled, its value stays readable */}
                  <fieldset className="ff-control" role="presentation" disabled={rule?.read_only || locked}>
                    {typeof f === 'object' && f.picker ? (
                      <RefPicker
                        m={m}
                        f={f}
                        id={id}
                        form={node.id}
                        ctx={ctx}
                        value={drawn[n]}
                        values={drawn}
                        meta={meta}
                        other={all.includes(otherOf(m) ?? '')}
                        filling={!rule?.read_only && !otherAsked(meta, shown, drawn, labels, otherOf(m) ?? '') && (p.mode === 'create' || (sourceOf(m)?.depends.some((d) => d.on !== undefined && touched.has(d.on)) ?? false))}
                        label={pickedName(n, labels, values, m?.label_column, !!rule?.read_only, src) || (otherOf(m) && values[otherOf(m)!] ? ctx.s('picker.other', 'Other') : undefined)}
                        err={errors[n]}
                        set={(v, l, filled, auto) => change(n, v, l ?? '', filled, auto)}
                      />
                    ) : sourceOf(m)?.connector ? (
                      <LookupInput m={m!} n={n} id={id} ctx={ctx} value={drawn[n]} err={errors[n]} hint={!!hint} set={(v, filled) => change(n, v, undefined, filled)} />
                    ) : (
                      <Input m={m} f={f} id={id} value={drawn[n]} err={errors[n]} hint={!!hint} zone={zone} locale={ctx.locale} ctx={ctx} set={(v) => change(n, v)} />
                    )}
                  </fieldset>
                  {fieldHelp(f) && (
                    <span id={`${id}-help`} className="ff-hint" data-help>
                      {fieldHelp(f)}
                    </span>
                  )}
                  {hint && (
                    <span id={`${id}-hint`} className="ff-hint">
                      {interpolate(ctx.s(hint.key, hint.text), hint.params)}
                    </span>
                  )}
                  {errors[n] && (
                    <span id={`${id}-err`} className="ff-error" role="alert">
                      {errors[n]}
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        </FormSection>
      ))}
      {/* G-PCL-19: a pinned bar sticks to the foot of the drawer it is in (styles.css); elsewhere it is inline */}
      <div className="form-submit-bar" data-pinned={p.submit_bar === 'pinned' ? '' : undefined}>
        <button type="submit" className="btn primary" aria-disabled={enabled ? undefined : true} aria-busy={sending || undefined} disabled={!enabled}>
          {p.submit_label ?? ctx.s('form.submit')}
        </button>
      </div>
      {item && (
        <span role="status" className="form-saved" data-saved={status === 'form.saved' || undefined}>
          {status ? ctx.s(status) : ''}
        </span>
      )}
    </form>
  );
};

export const RecordsTile = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const hint = useTileHint(p.hint);
  // a filter bar or panel over this tile (G7: a count over the period the reader picks) narrows its count
  const filter = tableFilter(ctx.state, node.id);
  const { res, loading } = useBinding(p, ctx, filter ? { filter } : undefined);
  // f-stats-period: `compare: previous` also counts the period before (a calendar span of a `timeframe@1` only)
  const prevFilter = p.compare === 'previous' ? previousFilter(ctx.state, node.id) : null;
  const prev = useBinding(prevFilter ? p : { ...p, query: undefined }, ctx, prevFilter ? { filter: prevFilter } : undefined);
  // the pack's own text for a refused read, as a detail or a form shows it
  const meta = useMeta(ctx, bindingQuery(p, ctx));
  const row = res.rows[0];
  const value = row ? getPath(row, p.value) : undefined;
  // the change only once both counts are of the chosen period: an old row kept while a read runs is not (rev8 #528)
  const before = prevFilter && !loading && !prev.loading && !prev.res.error ? prev.res.rows[0] : undefined;
  const change = before ? trend(value, getPath(before, p.value)) : null;
  const tone = tileTone('neutral', p.tone);
  // G-PCL-9: the label above the value when the theme says so (reading order follows the drawing order)
  const labelFirst = ctx.theme['tile.label.placement'] === 'before';
  const labelEl = <span className="tile-label">{p.label}</span>;
  const caption = captionText(p, res.error ? undefined : row, ctx.locale, formatOptions(ctx));
  const body = (
    <>
      {p.icon ? <Icon name={p.icon} size={24} /> : null}
      {labelFirst ? labelEl : null}
      {res.error ? (
        <ErrorState ctx={ctx} error={res.error} meta={meta} />
      ) : loading && !row ? (
        <BlockState kind="loading" ctx={ctx} />
      ) : (
        <span className="tile-value">{row ? formatValue(value, p.format ?? 'number', ctx.locale, formatOptions(ctx)) : '…'}</span>
      )}
      {change ? <span className="tile-trend" data-trend={change.dir}>{trendText(ctx, change)}</span> : null}
      {labelFirst ? null : labelEl}
      {caption ? <span className="tile-caption">{caption}</span> : null}
    </>
  );
  return (
    <section aria-label={p.label} className="block tile" data-icon-placement={ctx.theme['tile.icon.placement']} data-label-placement={ctx.theme['tile.label.placement']} data-node={node.id} data-tone={tone} style={tileAccent(tone)} data-value={row ? String(value) : undefined} {...hintSection(hint, !!p.route)}>
      {p.route ? (
        <a href={toHash(p.route.route, scopeArgs(p.route.args, ctx))} {...hintLink(hint)}>
          {body}
        </a>
      ) : (
        body
      )}
      <TileHint {...hint} />
    </section>
  );
};

/** Drawer region: shown while the route argument `open_on` is set. */
export function Drawer({ node, ctx, body }: { node: any; ctx: RenderCtx; body: ReactNode }) {
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  if (!params[node.drawer.open_on]) return null;
  const close = node.drawer.close;
  const closing = { href: toHash(close.route, scopeArgs(close.args, ctx)), label: ctx.s('region.close_drawer', 'Close') };
  // G-PCL-16: the drawer's blocks word values as the list that opened it
  const worded = <WordedBy wording={drawerWording(ctx, node.drawer.open_on)}>{body}</WordedBy>;
  // G-UIK-1: an inline panel where the page lays the region out (above a list), not a dialog over the page
  if (node.drawer.presentation === 'inline') return <InlinePanel label={node.label} subtitle={node.drawer.subtitle} dismiss={closing} body={worded} />;
  // G-RESP-4: modal (scrim, focus kept inside, Escape closes, focus back to the opener)
  return <ModalDrawer label={node.label} dismiss={closing} body={worded} />;
}
export type { DocNode };

// ---- filter bar and saved views (records API): controls over tables of the page, through page state.

/** The query of a target table of the page (controls name their tables by node id). */
function targetQuery(ctx: RenderCtx, id: string): string | undefined {
  let q: string | undefined;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object' || q) return;
    if (n.type === 'block' && n.id === id) q = n.props?.query;
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(ctx.doc.root);
  return q;
}

/** Reason text from the screen strings, else the pack's refusal texts in the entity meta; `{field}` as its label. */
function reasonText(ctx: RenderCtx, meta: EntityMeta | null, code: string, params: Record<string, string>): string {
  const label = (f?: string) => (f ? (meta?.fields.find((x) => x.name === f)?.label ?? f) : '');
  const text = ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code);
  return interpolate(text, { ...params, ...(params.field ? { field: label(params.field) } : {}) });
}

function parseJson<T>(s: string | undefined): T | null {
  if (!s) return null;
  try {
    return JSON.parse(s) as T;
  } catch {
    return null;
  }
}

type BarField = { field: string; label?: string; ops?: string[]; query?: string; value?: string; option_label?: string };

/** Operators the bar offers for a field: those the server serves for it, narrowed to the config's `ops`. */
function opsOf(meta: EntityMeta | null, f: BarField | undefined, name: string): string[] {
  const fm = meta?.fields.find((x) => x.name === name);
  if (!meta || !fm) return [];
  // The kernel's operator table, served with the list contract (one source: docs/filters.md).
  const served: string[] = meta.list?.operators?.[name] ?? [];
  return f?.ops ? served.filter((o) => f.ops!.includes(o)) : served;
}

function TermEditor({ t, f, meta, ctx, set, idBase, fields, alt }: { t: DraftTerm; f: BarField | undefined; meta: EntityMeta | null; ctx: RenderCtx; set: (t: DraftTerm | null) => void; idBase: string; fields: BarField[]; alt: boolean }) {
  const fm = meta?.fields.find((x) => x.name === t.field);
  const rows = useBinding({}, ctx, {}, f?.query).res.rows;
  const options: { value: string; label: string }[] = f?.query
    ? rows.map((r: Row) => ({ value: String(r[f.value ?? 'id']), label: String(r[f.option_label ?? 'name']) }))
    : meta?.status_field === t.field
      ? meta!.states
      : (fm?.options ?? []);
  const name = f?.label ?? fm?.label ?? t.field;
  const ops = opsOf(meta, f, t.field);
  const spans = meta?.list?.spans ?? DEFAULT_SPANS;
  const input = fm?.type === 'int' ? 'number' : fm?.type === 'date' ? 'date' : fm?.type === 'timestamp' ? 'datetime-local' : 'text';
  const up = (patch: Partial<DraftTerm>) => set({ ...t, ...patch });
  const opId = `${idBase}-op`;
  return (
    <div className="filter-term" role="group" aria-label={name} data-field={t.field} data-op={t.op || undefined}>
      {alt ? (
        <select aria-label={ctx.s('filter.title')} value={t.field} onChange={(e) => set({ ...emptyTerm(e.target.value) })}>
          {fields.map((x) => (
            <option key={x.field} value={x.field}>
              {x.label ?? meta?.fields.find((m) => m.name === x.field)?.label ?? x.field}
            </option>
          ))}
        </select>
      ) : (
        <label htmlFor={opId}>{name}</label>
      )}
      <select id={opId} aria-label={`${name}: ${ctx.s('filter.title')}`} value={t.op} onChange={(e) => up({ op: e.target.value as DraftTerm['op'] })}>
        <option value="">{ctx.s('filter.any', 'Any')}</option>
        {ops.map((o) => (
          <option key={o} value={o}>
            {ctx.s(`filter.op.${o}`, o)}
          </option>
        ))}
      </select>
      {(t.op === 'eq' || t.op === 'contains' || t.op === 'starts_with') &&
        (t.op === 'eq' && options.length ? (
          <select aria-label={name} value={t.value} onChange={(e) => up({ value: e.target.value })}>
            <option value="">—</option>
            {options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        ) : (
          <input aria-label={name} type={t.op === 'contains' ? 'search' : fm?.type === 'bool' ? 'text' : input} value={t.value} onChange={(e) => up({ value: e.target.value })} />
        ))}
      {(t.op === 'in' || t.op === 'not_in' || t.op === 'contains_any') &&
        (options.length ? (
          <span className="filter-values" role="group" aria-label={`${name}: ${ctx.s(`filter.op.${t.op}`)}`}>
            {options.map((o) => (
              <label key={o.value} className="chk">
                <input
                  type="checkbox"
                  value={o.value}
                  checked={t.values.includes(o.value)}
                  onChange={(e) => up({ values: e.target.checked ? [...t.values, o.value] : t.values.filter((v) => v !== o.value) })}
                />
                {o.label}
              </label>
            ))}
          </span>
        ) : (
          <input aria-label={name} value={t.values.join(',')} onChange={(e) => up({ values: e.target.value.split(',').map((v) => v.trim()).filter(Boolean) })} />
        ))}
      {t.op === 'range' && (
        <>
          <input aria-label={`${name}: ${ctx.s('filter.from')}`} type={input} value={t.from} onChange={(e) => up({ from: e.target.value })} />
          <input aria-label={`${name}: ${ctx.s('filter.to')}`} type={input} value={t.to} onChange={(e) => up({ to: e.target.value })} />
        </>
      )}
      {t.op === 'relative' && (
        <>
          <select aria-label={`${name}: ${ctx.s('filter.op.relative')}`} value={t.span} onChange={(e) => up({ span: e.target.value })}>
            <option value="">—</option>
            {spans.map((x) => (
              <option key={x} value={x}>
                {ctx.s(`filter.span.${x}`, x)}
              </option>
            ))}
          </select>
          {SPANS_WITH_N.has(t.span) && <input aria-label={`${name}: ${ctx.s('filter.days')}`} type="number" min={1} value={t.n} onChange={(e) => up({ n: e.target.value })} />}
        </>
      )}
      {alt && (
        <button type="button" className="btn" onClick={() => set(null)}>
          {ctx.s('filter.remove')}
        </button>
      )}
    </div>
  );
}

export const FilterBar = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const targets: string[] = p.targets;
  // worded as the target list words its values (G-PCA-21)
  const entityMeta = useMeta(ctx, targetQuery(ctx, targets[0]));
  const meta = useMemo(() => relabelMeta(entityMeta, targetNode(ctx.doc.root, targets[0])?.props.option_labels), [entityMeta, ctx.doc.root, targets[0]]);
  const fields: BarField[] = p.fields.map((f: any) => (typeof f === 'string' ? { field: f } : f));
  const initial = (): Draft => fields.map((f) => [emptyTerm(f.field)]);
  const current = ctx.state?.[stateKey.filter(targets[0])] ?? '';
  const [draft, setDraft] = useState<Draft>(initial);
  const [emitted, setEmitted] = useState('');
  const [custom, setCustom] = useState(false);
  // A filter set from outside (a saved view) is shown in the bar when it can be; otherwise the bar says so.
  useEffect(() => {
    if (current === emitted) return;
    setEmitted(current);
    const d = draftOf(parseJson(current));
    if (d === null) return setCustom(true);
    setCustom(false);
    const present = new Set(d.flat().map((t) => t.field));
    setDraft([...d, ...fields.filter((f) => !present.has(f.field)).map((f) => [emptyTerm(f.field)])]);
  }, [current]);
  const typeOf = (name: string) => meta?.fields.find((x) => x.name === name)?.type ?? 'text';
  const emit = (d: Draft | null) => {
    const f = d ? filterOf(d, typeOf) : null;
    const json = f ? JSON.stringify(f) : '';
    setEmitted(json);
    setCustom(false);
    for (const t of targets) ctx.setState?.(stateKey.filter(t), json || null);
  };
  const setTerm = (gi: number, ti: number, t: DraftTerm | null) =>
    setDraft(draft.map((g, i) => (i !== gi ? g : t ? g.map((x, j) => (j === ti ? t : x)) : g.filter((_, j) => j !== ti))).filter((g) => g.length));
  const title = p.title ?? ctx.s('filter.title');
  return (
    <form className="block filter-bar" data-node={node.id} data-filter={current || undefined} aria-label={title} onSubmit={(e) => (e.preventDefault(), emit(draft))}>
      {draft.map((g, gi) => (
        <div key={gi} className="filter-group" data-group={gi}>
          {g.map((t, ti) => (
            <TermEditor key={ti} t={t} f={fields.find((x) => x.field === t.field)} meta={meta} ctx={ctx} fields={fields} alt={ti > 0} idBase={`${node.id}-${gi}-${ti}`} set={(x) => setTerm(gi, ti, x)} />
          ))}
          {p.groups && (
            <button type="button" className="btn" data-or={gi} onClick={() => setDraft(draft.map((x, i) => (i === gi ? [...x, emptyTerm(x[0].field)] : x)))}>
              {ctx.s('filter.or')}
            </button>
          )}
        </div>
      ))}
      {custom && <p role="status">{ctx.s('filter.custom')}</p>}
      <button type="submit" className="btn primary">
        {ctx.s('filter.apply')}
      </button>
      <button type="button" className="btn" onClick={() => (setDraft(initial()), emit(null))}>
        {ctx.s('filter.clear')}
      </button>
    </form>
  );
};

export const SavedViews = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const target: string = p.targets[0];
  const tq = targetQuery(ctx, target);
  const entity = tq ? api(ctx).queries[tq]?.entity : undefined;
  const meta = useMeta(ctx, tq);
  const [views, setViews] = useState<SavedView[]>([]);
  const [sel, setSel] = useState('');
  const [name, setName] = useState('');
  const [error, setError] = useState('');
  const [reload, setReload] = useState(0);
  useEffect(() => {
    if (!entity) return;
    let on = true;
    api(ctx)
      .views(entity)
      .then((r) => on && (setViews(r.items), setError(r.error ? reasonText(ctx, meta, r.error.code, r.error.params) : '')));
    return () => {
      on = false;
    };
  }, [entity, reload, meta]);
  const current = views.find((v) => v.id === sel);
  const apply = (v: SavedView | undefined) => {
    setSel(v?.id ?? '');
    const d = v?.definition ?? {};
    ctx.setState?.(stateKey.filter(target), d.filter ? JSON.stringify(d.filter) : null);
    ctx.setState?.(stateKey.columns(target), d.columns?.length ? JSON.stringify(d.columns) : null);
    ctx.setState?.(stateKey.sort(target), sortParam(d.sort as any) || null);
  };
  const save = async () => {
    if (!entity || !name.trim()) return;
    const filter = parseJson(ctx.state?.[stateKey.filter(target)]);
    const columns = parseJson<string[]>(ctx.state?.[stateKey.columns(target)]);
    const sort = viewSort(ctx.state?.[stateKey.sort(target)] ?? '');
    const r = await api(ctx).saveView(entity, { name: name.trim(), definition: { ...(filter ? { filter } : {}), ...(columns ? { columns } : {}), ...(sort ? { sort } : {}) } });
    if (!r.ok) return setError(reasonText(ctx, meta, r.error.code, r.error.params));
    setError('');
    setName('');
    setSel(r.view.id);
    setReload((n) => n + 1);
  };
  const remove = async () => {
    if (!entity || !current) return;
    const r = await api(ctx).deleteView(entity, current.id);
    if (!r.ok && r.error) return setError(reasonText(ctx, meta, r.error.code, r.error.params));
    apply(undefined);
    setReload((n) => n + 1);
  };
  const title = p.title ?? ctx.s('view.title');
  const selId = `${node.id}-view`;
  const nameId = `${node.id}-name`;
  return (
    <section className="block saved-views" data-node={node.id} data-view={sel || undefined} aria-label={title}>
      <label htmlFor={selId}>{title}</label>
      <select id={selId} value={sel} onChange={(e) => apply(views.find((v) => v.id === e.target.value))}>
        <option value="">{ctx.s('view.none')}</option>
        {views.map((v) => (
          <option key={v.id} value={v.id}>
            {v.role ? `${v.name} (${ctx.s('view.shared')})` : v.name}
          </option>
        ))}
      </select>
      {current?.mine && (
        <button type="button" className="btn" onClick={remove}>
          {ctx.s('view.delete')}
        </button>
      )}
      {current && current.degraded.length > 0 && (
        <div role="status" className="view-degraded">
          <p>{ctx.s('view.degraded')}</p>
          <ul>
            {current.degraded.map((d, i) => (
              <li key={i} data-reason={d.code}>
                {reasonText(ctx, meta, d.code, d.params)}
              </li>
            ))}
          </ul>
        </div>
      )}
      {p.save !== false && (
        <span className="view-save">
          <label htmlFor={nameId}>{ctx.s('view.name')}</label>
          <input id={nameId} value={name} onChange={(e) => setName(e.target.value)} />
          <button type="button" className="btn" disabled={!name.trim()} onClick={save}>
            {ctx.s('view.save')}
          </button>
        </span>
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  );
};
