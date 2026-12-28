// `table@1` and `table@2` on the records API, native: a list read page by page from the server with the block's own
// controls (search, equality filters, sortable headers, a table/cards toggle, a create link, a pager), each row's
// commands with the reason when one is not offered, and the loading, empty and error states. It draws as cards under
// the cards threshold of its own width (phones), as a table above it: the web renderer's container rule, measured with
// `onLayout`. Same props as the web block (schema/src/blocks/table.ts); CSV export is a download, which the phone app
// does not offer: the prop is accepted and draws nothing here.
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { Pressable, View } from 'react-native';
import { TextInput } from '../../text.tsx';
import type { DocAction } from '@s4/schema';
import {  activeFilters, tableFilter, tenantTable, cardColumns, fitting, tableFilterControl, blankValue, cardBadgeFormat, cardBadgeIcons, cardFieldFormat, columnFor, columnValue, evalArgs, fieldOf, formatValue, goToPage, countText, interpolate, pageCount, pageItems, podiumOf, rankField, ranks, LAYOUT, stateKey, type EntityMeta, type Row, relabelMeta  } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { BlockState, Btn, Card, ErrorState, Formatted, H, Link, RowAction, RowActions, shownFor, Txt, useMeta, useRecords, useT, WithIcon, type Records } from '../kit.tsx';
import { cardOf, columnsFor, display, drawsCards, formatOptions, labelOf, nextSort, rangeText, sortState, zoneOf } from './logic.ts';
import { selectionScope, useSelection } from '../../../../web/src/blocks/bulk-bar/hooks.ts';

function useDebounced<T>(v: T, ms: number): T {
  const [d, setD] = useState(v);
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms);
    return () => clearTimeout(t);
  }, [v, ms]);
  return d;
}

/** The list's controls, owned by the block or (sort, typed filter, columns) by the page state a filter bar shares. */
export type ListControls = {
  q: string;
  setQ(v: string): void;
  filters: Record<string, string>;
  setFilter(field: string, v: string): void;
  sort: string;
  setSort(v: string): void;
  page: number;
  setPage(n: number): void;
  view: 'table' | 'cards';
  setView(v: 'table' | 'cards'): void;
};

export function NativeRecordsTable({ node, ctx }: NodeProps) {
  const p = node.props;
  // the entity's metadata, worded as this list words its values (G-PCA-21)
  const entityMeta = useMeta(ctx, p.query);
  const meta = useMemo(() => relabelMeta(entityMeta, p.option_labels), [entityMeta, p.option_labels]);
  const [q, setQ] = useState('');
  const dq = useDebounced(q, 300);
  const [filters, setFilters] = useState<Record<string, string>>({});
  const [ownSort, setOwnSort] = useState('');
  const sort = ctx.state?.[stateKey.sort(node.id)] ?? ownSort;
  const setSort = (v: string) => (ctx.setState ? ctx.setState(stateKey.sort(node.id), v) : setOwnSort(v));
  // its preset, its controls and its timeframe's term, as on the web (rev8 #528)
  const filter = tableFilter(ctx.state, node.id);
  const [page, setPage] = useState(0);
  const [view, setView] = useState<'table' | 'cards'>(p.default_view ?? 'table');
  const size: number = p.page_size ?? 25;
  const extra = useMemo(() => {
    const e: Record<string, string> = { offset: String(page * size), limit: String(size) };
    if (dq) e.q = dq;
    if (sort) e.sort = sort;
    if (filter) e.filter = filter;
    for (const [k, v] of Object.entries(filters)) if (v) e[`f.${k}`] = v;
    return e;
  }, [dq, sort, page, size, filters, filter]);
  useEffect(() => setPage(0), [dq, sort, filter, JSON.stringify(filters)]);
  const data = useRecords(p, ctx, extra);
  const controls: ListControls = { q, setQ, filters, setFilter: (f, v) => setFilters({ ...filters, [f]: v }), sort, setSort, page, setPage, view, setView };
  return <RecordsListView node={node} ctx={ctx} meta={meta} data={data} controls={controls} />;
}

/** The list as drawn from its data and controls (no fetching): what the unit tests render from catalogue cases. */
export function RecordsListView({ node, ctx, meta, data, controls, width: fixedWidth }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records; controls: ListControls; width?: number }) {
  const p = useMemo(() => tenantTable(node.props, meta), [node.props, meta]);
  const th = useT();
  const [measured, setW] = useState<number | null>(null);
  const width = fixedWidth ?? measured;
  const { res, loading, error } = data;
  const size: number = p.page_size ?? 25;
  const total = res.total ?? res.rows.length;
  const cols: any[] = columnsFor(p.columns, ctx.state?.[stateKey.columns(node.id)]);
  const acts: DocAction[] = p.row_actions ?? [];
  const link = (row: Row) => (p.row_action?.kind === 'route' ? { route: p.row_action.route as string, args: evalArgs(p.row_action.args, { ...ctx.scope, row }) } : null);
  const opts = (row: Row, tones?: unknown) => formatOptions(ctx.doc, tones, zoneOf(p, row));
  const cell = (row: Row, c: any, to: ReturnType<typeof link> = null): ReactNode => {
    const f = fieldOf(c);
    const fmt = typeof c === 'string' ? undefined : c.format;
    // a pill's value -> tone map (`tone_map`, G25) and value -> icon map (`icon_map`, G-PCL-6), as on the web
    const tones = typeof c === 'string' ? undefined : (c.tone_map ?? c.tones);
    const icons = typeof c === 'string' ? undefined : c.icon_map;
    const v = columnValue(row, c);
    const main = to ? <Link ctx={ctx} to={to}>{display(meta, f, v, fmt, ctx.locale, opts(row))}</Link> : <Formatted v={v} format={fmt} ctx={ctx} tones={tones} icons={icons} zone={zoneOf(p, row)} text={display(meta, f, v, fmt, ctx.locale, opts(row, tones))} />;
    // G-PCL-14: an empty second field draws no second line, never a dash under the value
    const second = typeof c === 'string' || !c.secondary || blankValue(row[c.secondary]) ? null : display(meta, c.secondary, row[c.secondary], undefined, ctx.locale, opts(row));
    if (!c.icon && second === null) return main;
    return (
      <View style={{ gap: 2 }}>
        {c.icon ? <WithIcon name={c.icon}>{main}</WithIcon> : main}
        {second === null ? null : <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{second}</Txt>}
      </View>
    );
  };
  // the row's actions it shows: `show_if`, and a refused one that hides (G-PCL-3) left out, as on the web
  const actions = (row: Row) => {
    const shown = acts.map((a, i) => ({ a, i })).filter(({ a }) => shownFor(a as { show_if?: string; command?: string; when_unavailable?: string }, ctx, row));
    return shown.length > 0 ? (
      <RowActions>
        {shown.map(({ a, i }) => (
          <RowAction key={i} a={a} ctx={ctx} row={row} meta={meta} />
        ))}
      </RowActions>
    ) : null;
  };
  const cards = drawsCards(controls.view, width, LAYOUT.cardsBelow);
  // G-PCW-5: the rows a bulk bar on the page acts on, picked here (as on the web)
  const nameOf = (row: Row) => (cols[0] === undefined ? '' : String(display(meta, fieldOf(cols[0]), columnValue(row, cols[0]), undefined, ctx.locale, opts(row)) ?? ''));
  const sel = useSelection(ctx, node.id, res.rows.map((r) => ({ id: String(r.id), version: r.version, row: r, name: nameOf(r) })), selectionScope(controls.q, tableFilter(ctx.state, node.id), controls.filters));
  const box = (on: boolean | 'mixed', label: string, onPress: () => void) => (
    <Pressable role="checkbox" aria-checked={on} aria-label={label} onPress={onPress} style={{ minWidth: 44, minHeight: 44, justifyContent: 'center' }}>
      <View aria-hidden style={{ width: 22, height: 22, borderWidth: 2, borderColor: th.c('text.muted'), borderRadius: 4, backgroundColor: on === true ? th.c('brand.primary') : 'transparent' }} />
    </Pressable>
  );
  const pick = (row: Row) => {
    const id = String(row.id);
    const name = cols[0] === undefined ? '' : display(meta, fieldOf(cols[0]), columnValue(row, cols[0]), undefined, ctx.locale, opts(row));
    return box(sel.has(id), interpolate(ctx.s('table.select_row', 'Select {name}'), { name: name || id }), () => sel.set(id, !sel.has(id)));
  };
  const pad = { paddingVertical: th.space(2), paddingHorizontal: th.space(2), flex: 1, minWidth: 0 };
  // G47: each row's position in a ranked list, from the list's offset, ties on the ranked field sharing one (as on the web)
  const rankOf = p.rank ? ranks(res.rows as Record<string, unknown>[], rankField(p.rank, controls.sort || undefined), controls.page * (p.page_size ?? 25)) : null;
  const rankText = (i: number) => (rankOf ? formatValue(rankOf[i], 'rank', ctx.locale) : '');
  const rankMark = (i: number) => (rankOf ? <Txt style={{ fontWeight: podiumOf(rankOf[i], p.rank.podium) ? '700' : '600' }}>{rankText(i)}</Txt> : null);
  let body: ReactNode;
  if (error) body = <ErrorState ctx={ctx} error={error} meta={meta} />;
  else if (loading && res.rows.length === 0) body = <BlockState kind="loading" ctx={ctx} />;
  else if (res.rows.length === 0) body = <BlockState kind="empty" ctx={ctx} text={p.empty?.label} icon={p.empty?.icon} title={p.empty?.title} />;
  else if (width === null) body = null;
  else if (cards) {
    const card = cardOf(p, cardColumns(cols));
    body = (
      <View role="list" style={{ gap: th.space(2) }}>
        {res.rows.map((row, ri) => {
          const l = link(row);
          const title = display(meta, card.title, columnValue(row, columnFor(card.title, p.columns)), cardFieldFormat(card.title, p.columns, meta), ctx.locale, opts(row));
          return (
            <View role="listitem" key={String(row.id)} testID={`row-${row.id}`} style={{ backgroundColor: th.c('surface.base'), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(3), gap: th.space(1) }}>
              {sel.on && pick(row)}
              {rankMark(ri)}
              {l ? <Link ctx={ctx} to={l}>{title}</Link> : <Txt style={{ fontWeight: '600' }}>{title}</Txt>}
              {card.meta && card.meta.length > 0 ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{card.meta.map((m) => display(meta, m, columnValue(row, columnFor(m, p.columns)), cardFieldFormat(m, p.columns, meta), ctx.locale, opts(row))).join(' · ')}</Txt> : null}
              {card.badge ? <Formatted v={row[card.badge]} format="pill" ctx={ctx} tones={card.tones} icons={cardBadgeIcons(card.badge, p.columns)} text={display(meta, card.badge, row[card.badge], cardBadgeFormat(card.badge, p.columns, meta), ctx.locale, opts(row, card.tones))} /> : null}
              {actions(row)}
            </View>
          );
        })}
      </View>
    );
  } else {
    const shown = fitting(cols, width, (rankOf ? 1 : 0) + (acts.length > 0 ? 1 : 0));
    const gone = cols.filter((c) => !shown.includes(c)).map((c) => labelOf(ctx.doc.strings, meta, c));
    const table = (
      <View role="table" aria-label={p.title ?? node.id}>
        <View role="rowgroup">
          <View role="row" style={{ flexDirection: 'row', borderBottomWidth: 1, borderColor: th.c('surface.border') }}>
            {sel.on && <View role="columnheader">{box(sel.all === 'all' ? true : sel.all === 'some' ? 'mixed' : false, ctx.s('table.select_page', 'Select the rows on this page'), () => sel.setAll(sel.all !== 'all'))}</View>}
            {rankOf && (
              <View role="columnheader" style={pad}>
                <Txt style={{ fontWeight: '700' }}>{p.rank.label ?? ctx.s('table.rank', 'Rank')}</Txt>
              </View>
            )}
            {shown.map((c) => {
              const f = fieldOf(c);
              const sortable = typeof c === 'object' && c.sort;
              const dir = sortState(controls.sort, f);
              return (
                <View role="columnheader" aria-sort={sortable ? dir : undefined} key={f} style={pad}>
                  {sortable ? (
                    <Pressable role="button" onPress={() => controls.setSort(nextSort(controls.sort, f))} style={{ minHeight: 44, justifyContent: 'center' }}>
                      <Txt style={{ fontWeight: '700' }}>{`${labelOf(ctx.doc.strings, meta, c)}${dir === 'ascending' ? ' ▲' : dir === 'descending' ? ' ▼' : ''}`}</Txt>
                    </Pressable>
                  ) : (
                    <Txt style={{ fontWeight: '700' }}>{labelOf(ctx.doc.strings, meta, c)}</Txt>
                  )}
                </View>
              );
            })}
            {acts.length > 0 && (
              <View role="columnheader" style={pad}>
                <Txt style={{ fontWeight: '700' }}>{ctx.s('table.actions')}</Txt>
              </View>
            )}
          </View>
        </View>
        <View role="rowgroup">
          {res.rows.map((row, ri) => (
            <View role="row" key={String(row.id)} testID={`row-${row.id}`} aria-selected={sel.on ? sel.has(String(row.id)) : undefined} style={{ flexDirection: 'row', borderBottomWidth: 1, borderColor: th.c('surface.border') }}>
              {sel.on && <View role="cell">{pick(row)}</View>}
              {rankOf && (
                <View role="cell" style={pad}>
                  {rankMark(ri)}
                </View>
              )}
              {shown.map((c, i) => {
                const l = i === 0 ? link(row) : null;
                return (
                  <View role="cell" key={fieldOf(c)} style={pad}>
                    {cell(row, c, l)}
                  </View>
                );
              })}
              {acts.length > 0 && (
                <View role="cell" style={pad}>
                  {actions(row)}
                </View>
              )}
            </View>
          ))}
        </View>
      </View>
    );
    body = (
      <>
        {gone.length > 0 && <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{interpolate(ctx.s('table.columns_hidden', 'Hidden at this width: {names}'), { names: gone.join(', ') })}</Txt>}
        {table}
      </>
    );
  }
  const create = p.create && (p.create.call || res.can[p.create.command] !== false) ? p.create : null;
  // G-PCC-PW5: a compact toolbar folds the filters behind one button that names how many are set
  const compact = p.toolbar === 'compact';
  const [filtersOpen, setFiltersOpen] = useState(false);
  const setCount = activeFilters(controls.filters);
  return (
    <Card>
      <View testID={`node-${node.id}`} aria-busy={loading || undefined} onLayout={(e) => setW(e.nativeEvent.layout.width)} style={{ gap: th.space(2) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {p.search || (p.filters ?? []).length || p.view_toggle || create ? (
          <View role="toolbar" aria-label={p.title ?? node.id} style={{ gap: th.space(2) }}>
            {p.search ? (
              <TextInput
                role="searchbox"
                aria-label={p.search.label ?? ctx.s('table.search', 'Search')}
                placeholder={p.search.label ?? ctx.s('table.search', 'Search')}
                value={controls.q}
                onChangeText={controls.setQ}
                style={{ minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), fontSize: th.font, color: th.c('text.default') }}
              />
            ) : null}
            {compact && (p.filters ?? []).length > 0 ? (
              <Btn
                label={setCount ? countText(ctx, 'table.filters_active', setCount, 'Filters, {n} set') : ctx.s('table.filters', 'Filters')}
                expanded={filtersOpen}
                onPress={() => setFiltersOpen(!filtersOpen)}
              />
            ) : null}
            {!compact || filtersOpen
              ? (p.filters ?? []).map((f: any) => (
                  <ListFilter key={f.field} f={f} meta={meta} ctx={ctx} value={controls.filters[f.field] ?? ''} set={(v) => controls.setFilter(f.field, v)} />
                ))
              : null}
            {p.view_toggle ? (
              <View role="group" aria-label={ctx.s('table.view', 'View')} style={{ flexDirection: 'row', gap: th.space(1) }}>
                {(['table', 'cards'] as const).map((v) => (
                  <Btn key={v} label={ctx.s(`table.view_${v}`, v)} pressed={controls.view === v} onPress={() => controls.setView(v)} />
                ))}
              </View>
            ) : null}
            {create ? (
              <Link ctx={ctx} to={{ route: create.route, args: evalArgs(create.args, ctx.scope) }}>
                {create.label ?? (create.call ? ctx.s(`call.${create.call}`, '+') : ctx.s(`command.${create.command}`, '+'))}
              </Link>
            ) : null}
          </View>
        ) : null}
        {!error && res.rows.length > 0 && p.pager !== 'numbered' ? (
          <Txt role={undefined} style={{ color: th.c('text.muted'), fontSize: th.small }}>
            {rangeText(ctx.s('table.range', '{from}–{to} of {total}'), controls.page, size, res.rows.length, total)}
          </Txt>
        ) : null}
        {body}
        {p.pager === 'numbered' && !error && total > 0 ? <NumberedPager ctx={ctx} page={controls.page} size={size} shown={res.rows.length} total={total} setPage={controls.setPage} /> : null}
        {p.pager !== 'numbered' && total > size ? (
          <View role="navigation" aria-label={ctx.s('table.pages', 'Pages')} style={{ flexDirection: 'row', gap: th.space(2) }}>
            <Btn label={ctx.s('table.prev', 'Previous')} disabled={controls.page === 0} onPress={() => controls.setPage(controls.page - 1)} />
            <Btn label={ctx.s('table.next', 'Next')} disabled={(controls.page + 1) * size >= total} onPress={() => controls.setPage(controls.page + 1)} />
          </View>
        ) : null}
      </View>
    </Card>
  );
}

/** The numbered pager (G-PCC-PW5), as on the web: "Showing x–y of n", Previous, the page numbers with gaps (the
 *  current one pressed), Next and a "Go to" page entry. */
function NumberedPager({ ctx, page, size, shown, total, setPage }: { ctx: RenderCtx; page: number; size: number; shown: number; total: number; setPage: (p: number) => void }) {
  const th = useT();
  const pages = pageCount(total, size);
  const [entry, setEntry] = useState('');
  const go = () => {
    const to = goToPage(entry, pages);
    if (to !== null) setPage(to);
    setEntry('');
  };
  const range = { from: String(total ? page * size + 1 : 0), to: String(Math.min(total, page * size + shown)), total: String(total) };
  return (
    <View style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between', gap: th.space(2) }}>
      <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{interpolate(ctx.s('table.showing', 'Showing {from}–{to} of {total}'), range)}</Txt>
      {pages > 1 ? (
        <View role="navigation" aria-label={ctx.s('table.pages', 'Pages')} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(1) }}>
          <Btn label={ctx.s('table.prev', 'Previous')} disabled={page === 0} onPress={() => setPage(page - 1)} />
          {pageItems(page, pages).map((it, i) => (it === 'gap' ? <Txt key={`gap-${i}`}>…</Txt> : <Btn key={it} label={String(it + 1)} pressed={it === page} onPress={() => setPage(it)} />))}
          <Btn label={ctx.s('table.next', 'Next')} disabled={page + 1 >= pages} onPress={() => setPage(page + 1)} />
          <TextInput
            aria-label={ctx.s('table.go_to', 'Go to page')}
            placeholder={ctx.s('table.go_to', 'Go to page')}
            inputMode="numeric"
            value={entry}
            onChangeText={setEntry}
            onSubmitEditing={go}
            style={{ minWidth: 96, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), paddingVertical: th.space(1), color: th.c('text.default') }}
          />
        </View>
      ) : null}
    </View>
  );
}

/** An equality filter: its options (a query's rows, the states, or the field's options) as choice buttons, "All" first. */
function ListFilter({ f, meta, ctx, value, set }: { f: any; meta: EntityMeta | null; ctx: RenderCtx; value: string; set: (v: string) => void }) {
  const th = useT();
  const fm = meta?.fields.find((x) => x.name === f.field);
  const rows = useRecords({}, ctx, {}, f.query).res.rows;
  const options: { value: string; label: string }[] = f.query
    ? rows.map((r: Row) => ({ value: String(r[f.value ?? 'id']), label: String(r[f.option_label ?? 'name']) }))
    : meta?.status_field === f.field
      ? meta!.states
      : (fm?.options ?? []);
  const label = f.label ?? fm?.label ?? f.field;
  // G-PCW-24: as on the web, a field with no choices draws yes/no or a text box, by the kernel's operators
  const ops = meta?.list?.operators?.[f.field];
  const ctl = ops ? tableFilterControl(f, options.length, !!fm?.ref, ops) : 'choice';
  const [typed, setTyped] = useState(value);
  useEffect(() => setTyped(value), [value]);
  if (ctl === 'text')
    return (
      <View style={{ gap: th.space(1) }}>
        <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{label}</Txt>
        <TextInput
          aria-label={label}
          value={typed}
          onChangeText={setTyped}
          onSubmitEditing={() => set(typed.trim())}
          onBlur={() => typed !== value && set(typed.trim())}
          style={{ minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), fontSize: th.font, color: th.c('text.default') }}
        />
      </View>
    );
  const shown = ctl === 'yesno' ? [{ value: 'true', label: ctx.s('table.yes', 'Yes') }, { value: 'false', label: ctx.s('table.no', 'No') }] : options;
  return (
    <View role="radiogroup" aria-label={label} style={{ gap: th.space(1) }}>
      <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{label}</Txt>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
        {[{ value: '', label: ctx.s('table.all', 'All') }, ...shown].map((o) => (
          <Btn key={o.value} role="radio" label={o.label} pressed={value === o.value} onPress={() => set(o.value)} />
        ))}
      </View>
    </View>
  );
}
