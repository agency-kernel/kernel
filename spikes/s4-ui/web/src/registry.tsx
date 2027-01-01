// Web registry: React DOM components for the 6 primitives and the spike blocks.
import { Component, useState, type ComponentType, type CSSProperties, type ReactNode } from 'react';
import { REPEAT_ITEM, type DocAction, type DocNode } from '@s4/schema';
import { bothTimes, activePreset, breaksAnywhere, cardBadgeFormat, cardBadgeIcons, captionText, celBool, columnFor, columnValue, fieldLabel, fieldOf, formatValue, getPath, interpolate, presetState } from '@s4/runtime';
import { cardAccent, cardTones, CellFrame, columnFormat, Formatted, formatOptions, secondLine, tileAccent, tileTone } from './formats.tsx';
import { Icon } from './icons.tsx';
import { DetailSection } from './sections.tsx';
import { bindingResult, toHash, useBinding, useHoldPopups, type NodeProps, type Registry, type RenderCtx, useRepeatRows } from '@s4/runtime/host';
import { reportCrash, sectionCount, type Row } from '@s4/runtime';
import { LinkFrom } from './link-from.tsx';
import { PersonalGrid } from './dashboard.tsx';
import { FilterPanel } from './blocks/filter-panel/web.tsx';
import { Timeframe } from './blocks/timeframe/web.tsx';
import { foldOnPhone } from './blocks/filter-sheet/web.tsx';
import { ChartBlock } from './blocks/chart/web.tsx';
import { PageHeader } from './blocks/page-header/web.tsx';
import { WidgetCard } from './blocks/widget-card/web.tsx';
import { hintLink, hintSection, TileHint, useTileHint } from './blocks/tile/hint.tsx';
import { ModeSwitch } from './blocks/mode-switch/web.tsx';
import { BulkBar } from './blocks/bulk-bar/web.tsx';
import { ImportBlock } from './blocks/import/web.tsx';
import { WeeklyGrid } from './blocks/weekly-grid/web.tsx';
import { OrderBlock } from './blocks/order/web.tsx';
import { CompareBlock } from './blocks/compare/web.tsx';
import { ContactProofBlock } from './blocks/contact-proof/web.tsx';
import { QuizBlock } from './blocks/quiz/web.tsx';
import { timed } from './blocks/notice/timed.tsx';
import { BoardBlock } from './blocks/board/web.tsx';
import { MediaCards } from './blocks/media-card/web.tsx';
import { VideoCall } from './blocks/video-call/web.tsx';
import { Chooser } from './blocks/chooser/web.tsx';
import { InboxBlock } from './blocks/inbox/web.tsx';
import { OnboardingBlock } from './blocks/onboarding/web.tsx';
import { Media } from './blocks/media/web.tsx';
import { Drawer, FilterBar, RecordsDetail, RecordsForm, RecordsTable, RecordsTile, SavedViews, useMeta } from './records-blocks.tsx';
import { HistoryBlock } from './history-block.tsx';
import { SettingsBlock } from './settings-block.tsx';
import { RouteFormBlock } from './route-form-block.tsx';
import { RecordsCalendar } from './calendar-block.tsx';
import { initialView } from './calendar-views.ts';
import { DirectoryBlock } from './directory-block.tsx';
import { ConfirmDialog } from './blocks/confirm/web.tsx';
import { RowActionsMenu } from './blocks/table-limits/web.tsx';
import { splitActions } from './blocks/table-limits/overflow.ts';

const GAPS = ['var(--space-1)', 'var(--space-2)', 'var(--space-3)', 'var(--space-4)'];
const gap = (n?: number): CSSProperties => ({ gap: GAPS[(n && n >= 1 && n <= 4 ? n : 4) - 1] });

export function ActionButton({ a, ctx, row }: { a: DocAction; ctx: RenderCtx; row?: Row }) {
  const [asking, setAsking] = useState(false);
  // G-PCL-25: every action's `show_if` holds before it shows (a route or a link too, not only a command); the
  // server still decides what a command may do
  if ('show_if' in a && a.show_if && !celBool(a.show_if, { ...ctx.scope, row })) return null;
  if (a.kind === 'link_from') return <LinkFrom a={a} ctx={ctx} row={row} />;
  if (a.kind === 'link') {
    return (
      <a className="btn" href={a.href} target="_blank" rel="noopener noreferrer">
        {a.label}
      </a>
    );
  }
  if (a.kind === 'route') {
    return (
      <a className="btn" href={toHash(a.route, evalScope(a.args, ctx, row))}>
        {a.label ?? a.route}
      </a>
    );
  }
  if (a.kind === 'refresh')
    return (
      <button type="button" className="btn" data-refresh={a.nodes.join(' ')} onClick={() => ctx.run(a)}>
        {a.label}
      </button>
    );
  if (a.kind !== 'command') return null;
  const enabled = row ? row.can?.[a.command] === true : ctx.api.decide('command', a.command);
  const run = () => ctx.run(a, row ? { row } : undefined);
  return (
    <>
      <button
        type="button"
        className={`btn${a.confirm?.danger ? ' danger' : ''}`}
        aria-disabled={enabled ? undefined : true}
        onClick={() => enabled && (a.confirm ? setAsking(true) : run())}
      >
        {a.label}
      </button>
      {asking && a.confirm && <ConfirmDialog ask={{ text: a.confirm.text, label: a.label, danger: a.confirm.danger }} ctx={ctx} onNo={() => setAsking(false)} onYes={() => (setAsking(false), run())} />}
    </>
  );
}
function evalScope(args: Record<string, string> | undefined, ctx: RenderCtx, row?: Row) {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(args ?? {})) {
    const val = /^"[^"]*"$/.test(v) ? v.slice(1, -1) : getPath({ ...ctx.scope, row }, v);
    out[k] = String(val ?? '');
  }
  return out;
}

// ---------------- primitives
const Stack = ({ node, ctx }: NodeProps) => (
  <div className="stack" style={gap(node.gap)}>
    {node.children.map((c: DocNode) => ctx.render(c))}
  </div>
);

function gridCells(children: any[], ctx: RenderCtx, rowsOf: ReturnType<typeof useRepeatRows>): ReactNode[] {
  const cells: ReactNode[] = [];
  for (const c of children) {
    if (c.type === 'repeat') {
      rowsOf(c).forEach(({ key, row }) =>
        cells.push(
          <div key={`${c.id}-${key}`} className="cell" style={{ gridColumn: `span ${c.span ?? 12}` }}>
            {ctx.render(c.template, { [REPEAT_ITEM]: row })}
          </div>,
        ),
      );
    } else
      cells.push(
        <div key={c.id} className="cell" style={{ gridColumn: `span ${c.span ?? 12}` }}>
          {ctx.render(c)}
        </div>,
      );
  }
  return cells;
}
// k-dashboard-personal: a grid that declares `personal` shows the person's own layout (web/src/dashboard.tsx)
const Grid = ({ node, ctx }: NodeProps) => {
  const rowsOf = useRepeatRows(ctx);
  return node.personal ? (
    <PersonalGrid node={node} ctx={ctx} gap={gap(node.gap)} />
  ) : (
    <div className="grid" style={gap(node.gap)}>
      {gridCells(node.children, ctx, rowsOf)}
    </div>
  );
};

function TabsView({ id, tabs, ctx, scroll }: { id: string; tabs: { id: string; label: string; content: () => ReactNode }[]; ctx: RenderCtx; scroll?: boolean }) {
  const [active, setActive] = useState(0);
  const cur = Math.min(active, tabs.length - 1);
  return (
    <div className="tabs">
      <div role="tablist" className={scroll ? 'tablist scroll' : 'tablist'}>
        {tabs.map((t, i) => (
          <button key={t.id} role="tab" type="button" id={`tab-${id}-${t.id}`} aria-selected={i === cur} aria-controls={`panel-${id}`} onClick={() => setActive(i)}>
            {t.label}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`panel-${id}`} aria-labelledby={`tab-${id}-${tabs[cur].id}`} className="panel">
        {tabs[cur].content()}
      </div>
    </div>
  );
}
/** Tabs as filter presets over one table (G64): one strip, the node's one tab rendered once with the active preset's
 * filter on its table; the preset is in the address (the node's id), so a link, back and reload keep it. */
function PresetTabs({ node, ctx }: NodeProps) {
  const params = (ctx.scope.params ?? {}) as Record<string, string>;
  const cur = activePreset(node.presets, node.id, params);
  const inner = ctx.derive ? ctx.derive({ state: presetState(node.presets, cur, ctx.state) }) : ctx;
  return (
    <div className="tabs" data-presets={node.id}>
      <div role="tablist" className={node.variant === 'scroll' ? 'tablist scroll' : 'tablist'}>
        {node.presets.items.map((p: any) => (
          <button key={p.id} role="tab" type="button" id={`tab-${node.id}-${p.id}`} aria-selected={p.id === cur.id} aria-controls={`panel-${node.id}`} onClick={() => ctx.navigate(ctx.doc.route, { ...params, [node.id]: p.id })}>
            {p.label}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`panel-${node.id}`} aria-labelledby={`tab-${node.id}-${cur.id}`} className="panel">
        <div className="stack">{node.tabs[0].children.map((c: DocNode) => inner.render(c))}</div>
      </div>
    </div>
  );
}
const Tabs = ({ node, ctx }: NodeProps) => node.presets ? <PresetTabs node={node} ctx={ctx} /> : (
  <TabsView id={node.id} ctx={ctx} scroll={node.variant === 'scroll'} tabs={node.tabs.map((t: any) => ({ id: t.id, label: t.label, content: () => <div className="stack">{t.children.map((c: DocNode) => ctx.render(c))}</div> }))} />
);

const Split = ({ node, ctx }: NodeProps) => {
  const pane = (list: DocNode[]) => <div className="stack">{list.map((c) => ctx.render(c))}</div>;
  if (node.collapse === 'tabs')
    return (
      <TabsView
        id={node.id}
        ctx={ctx}
        tabs={[
          { id: 'primary', label: node.labels.primary, content: () => pane(node.primary) },
          { id: 'secondary', label: node.labels.secondary, content: () => pane(node.secondary) },
        ]}
      />
    );
  if (node.collapse === 'stack') return pane([...node.primary, ...node.secondary]);
  return (
    <div className="split" style={{ gridTemplateColumns: `minmax(0, ${node.ratio[0]}fr) minmax(0, ${node.ratio[1]}fr)` }}>
      {pane(node.primary)}
      {pane(node.secondary)}
    </div>
  );
};

/** G-PCL-10: a region's label drawn as its section title, with its icon and its query's total. */
const SectionTitle = ({ node, ctx }: NodeProps) => (
  <h2 className="section-title" id={`${node.id}-title`}>
    {node.title.icon ? <Icon name={node.title.icon} /> : null}
    <span>{node.label}</span>
    {node.title.count ? <SectionCount query={node.title.count.query} ctx={ctx} /> : null}
  </h2>
);
const SectionCount = ({ query, ctx }: { query: string; ctx: RenderCtx }) => {
  const n = sectionCount(useBinding({}, ctx, undefined, query).res);
  return n === undefined ? null : <span className="badge section-count">{formatValue(n, 'integer', ctx.locale)}</span>;
};

const Region = ({ node, ctx }: NodeProps) => {
  const [open, setOpen] = useState(node.collapsible ? !node.collapsible.collapsed : false);
  const inner = <div className="stack">{node.children.map((c: DocNode) => ctx.render(c))}</div>;
  const body = node.title ? (
    <>
      <SectionTitle node={node} ctx={ctx} />
      {inner}
    </>
  ) : (
    inner
  );
  if (node.drawer) return <Drawer node={node} ctx={ctx} body={body} />;
  // G27: a disclosure button; folded children are not drawn, so their blocks query only once opened
  if (node.collapsible)
    return (
      <section aria-label={node.label} className="region">
        <button type="button" className="btn" aria-expanded={open} aria-controls={`${node.id}-fold`} onClick={() => setOpen(!open)}>
          {node.collapsible.label}
        </button>
        <div id={`${node.id}-fold`}>{open && body}</div>
      </section>
    );
  if (node.collapse === 'sheet')
    return (
      <section aria-label={node.label} className="region">
        <button type="button" className="btn" aria-expanded={open} onClick={() => setOpen(!open)}>
          {interpolate(ctx.s(open ? 'region.close' : 'region.open'), { label: node.label })}
        </button>
        {open && body}
      </section>
    );
  return (
    <section aria-label={node.label} className="region">
      {body}
    </section>
  );
};

const Repeat = ({ node, ctx }: NodeProps) => {
  const rowsOf = useRepeatRows(ctx);
  return <div className="stack">{rowsOf(node).map(({ key, row }) => <div key={key}>{ctx.render(node.template, { [REPEAT_ITEM]: row })}</div>)}</div>;
};

// ---------------- blocks
function Cell({ row, col, ctx, inLink }: { row: Row; col: any; ctx: RenderCtx; inLink?: boolean }) {
  const v = columnValue(row, col);
  const fmt = typeof col === 'string' ? undefined : col.format;
  const main = <Formatted v={v} format={fmt} ctx={ctx} {...columnFormat(col)} inLink={inLink} />;
  if (typeof col === 'string' || (!col.icon && !col.secondary)) return main;
  return (
    <CellFrame icon={col.icon} secondary={col.secondary ? secondLine(getPath(row, col.secondary), formatValue(getPath(row, col.secondary), undefined, ctx.locale, formatOptions(ctx, col.secondary_as?.tone_map)), col.secondary_as, ctx) : undefined}>
      {main}
    </CellFrame>
  );
}

/** A mock row's actions: the first `inline` inline, the rest in its overflow menu (G77). */
function RowActions({ acts, ctx, row, inline: n }: { acts: DocAction[]; ctx: RenderCtx; row: Row; inline: unknown }) {
  const { inline, more } = splitActions(acts.map((a, i) => ({ a, i })), n);
  const el = ({ a, i }: { a: DocAction; i: number }) => <ActionButton key={i} a={a} ctx={ctx} row={row} />;
  return (
    <div className="row-actions">
      {inline.map(el)}
      <RowActionsMenu label={ctx.s('table.more_actions', 'More actions')} items={more.map(el)} />
    </div>
  );
}

const Table = (props: NodeProps) => (props.ctx.api.kind === 'records' ? <RecordsTable {...props} /> : <MockTable {...props} />);
const MockTable = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const res = bindingResult(p, ctx);
  const cols: any[] = p.columns;
  const acts: DocAction[] = p.row_actions ?? [];
  const rowLink = (row: Row) => (p.row_action?.kind === 'route' ? toHash(p.row_action.route, evalScope(p.row_action.args, ctx, row)) : null);
  const label = (c: any) => fieldLabel(ctx.doc.strings, fieldOf(c), typeof c === 'string' ? undefined : c.label);
  const fmtOf = (f: string) => cols.find((c) => fieldOf(c) === f)?.format;
  const cards = p.collapse === 'cards';
  return (
    <div className={`block table-block${cards ? ' collapsible' : ''}${p.density === 'compact' ? ' dense' : ''}`} data-node={node.id}>
      {p.title && <h2>{p.title}</h2>}
      {res.rows.length === 0 && <p>{ctx.s('table.empty')}</p>}
      {res.rows.length > 0 && (
        <div className="tbl-wrap">
          <table className="tbl">
            <thead>
              <tr>
                {cols.map((c) => (
                  <th key={fieldOf(c)} scope="col">
                    {label(c)}
                  </th>
                ))}
                {acts.length > 0 && <th scope="col">{ctx.s('table.actions')}</th>}
              </tr>
            </thead>
            <tbody>
              {res.rows.map((row) => (
                <tr key={row.id ?? JSON.stringify(row)}>
                  {cols.map((c, i) => (
                    <td key={fieldOf(c)} className={breaksAnywhere(columnValue(row, c)) ? 'cell-break' : undefined}>
                      {i === 0 && rowLink(row) ? (
                        <a href={rowLink(row)!}>
                          <Cell row={row} col={c} ctx={ctx} inLink />
                        </a>
                      ) : (
                        <Cell row={row} col={c} ctx={ctx} />
                      )}
                    </td>
                  ))}
                  {acts.length > 0 && (
                    <td>
                      <RowActions acts={acts} ctx={ctx} row={row} inline={p.row_actions_inline} />
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {cards && res.rows.length > 0 && (
        <ul className="cards">
          {res.rows.map((row) => {
            const card = p.card ?? { title: fieldOf(cols[0]), meta: cols.slice(1).map(fieldOf) };
            const title = formatValue(columnValue(row, columnFor(card.title, cols)), fmtOf(card.title), ctx.locale, formatOptions(ctx));
            const href = rowLink(row);
            const tones = cardTones(card, p.columns);
            const accent = cardAccent(card.badge ? getPath(row, card.badge) : undefined, tones, ctx);
            return (
              <li key={row.id ?? JSON.stringify(row)} className="card" data-tone={accent.tone} style={accent.style}>
                <p className="card-title">{href ? <a href={href}>{title}</a> : title}</p>
                {card.meta && <p className="meta">{card.meta.map((m: string) => formatValue(columnValue(row, columnFor(m, cols)), fmtOf(m), ctx.locale, formatOptions(ctx))).join(' · ')}</p>}
                {card.badge && <Formatted v={getPath(row, card.badge)} format="pill" ctx={ctx} tones={tones} icons={cardBadgeIcons(card.badge, cols)} text={formatValue(getPath(row, card.badge), cardBadgeFormat(card.badge, cols, null), ctx.locale, formatOptions(ctx, tones))} />}
                {acts.length > 0 && (
                  <div className="row-actions">
                    {acts.map((a, i) => (
                      <ActionButton key={i} a={a} ctx={ctx} row={row} />
                    ))}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
};

const Detail = (props: NodeProps) => (props.ctx.api.kind === 'records' && props.node.props.query ? <RecordsDetail {...props} /> : <MockDetail {...props} />);
const MockDetail = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const row = bindingResult(p, ctx).rows[0];
  if (!row) return null;
  const v = (f: any) => formatValue(getPath(row, fieldOf(f)), typeof f === 'string' ? undefined : f.format, ctx.locale, formatOptions(ctx));
  const actions = node.actions.map((a: DocAction, i: number) => <ActionButton key={i} a={a} ctx={ctx} row={row} />);
  if (p.variant === 'header')
    return (
      <div className="block detail-header" data-node={node.id}>
        <h2>{v(p.title)}</h2>
        {p.subtitle && <p className="meta">{p.subtitle.map((s: string) => formatValue(getPath(row, s), s === 'start' ? 'datetime-short' : undefined, ctx.locale, bothTimes(ctx.doc))).join(' · ')}</p>}
        {(p.badges ?? []).map((b: any) => (
          <Formatted key={b.field} v={getPath(row, b.field)} format="pill" ctx={ctx} tones={b.tone_map} />
        ))}
        {actions.length > 0 && <div className="row-actions">{actions}</div>}
      </div>
    );
  return (
    <div className="block detail" data-node={node.id}>
      {(p.sections ?? []).map((s: any) => (
        <DetailSection key={s.label} label={s.label} collapsed={s.collapsed}>
          <div className="fields">
            {s.fields.map((f: any) => (
              <div key={fieldOf(f)} className="field">
                <span className="k">{fieldLabel(ctx.doc.strings, fieldOf(f), typeof f === 'string' ? undefined : f.label)}</span>
                <span className="v">{v(f)}</span>
              </div>
            ))}
          </div>
        </DetailSection>
      ))}
      {actions.length > 0 && <div className="row-actions">{actions}</div>}
    </div>
  );
};

function FormField({ f, meta, value, set, ctx, id }: { f: any; meta: any; value: any; set: (v: any) => void; ctx: RenderCtx; id: string }) {
  const name = fieldOf(f);
  const label = typeof f === 'object' && f.label ? f.label : fieldLabel(ctx.doc.strings, name);
  const widget = typeof f === 'object' ? f.widget : undefined;
  const type = widget === 'checkbox' ? 'boolean' : widget === 'signature-pad' ? 'signature' : meta?.type ?? 'string';
  if (type === 'enum')
    return (
      <div className="ff">
        <span className="ff-label" id={`${id}-l`}>
          {label}
        </span>
        <div role="radiogroup" aria-labelledby={`${id}-l`} className="radios">
          {meta.options.map((o: string) => (
            <button key={o} type="button" role="radio" aria-checked={value === o} onClick={() => set(o)}>
              {ctx.s(`option.${o}`, o)}
            </button>
          ))}
        </div>
      </div>
    );
  if (type === 'boolean')
    return (
      <div className="ff ff-check">
        <input id={id} type="checkbox" checked={!!value} onChange={(e) => set(e.target.checked)} />
        <label htmlFor={id}>{label}</label>
      </div>
    );
  if (type === 'signature')
    return (
      <div className="ff">
        <span className="ff-label">{label}</span>
        <button type="button" className="sigpad" aria-pressed={!!value} onClick={() => set(!value)}>
          {value ? ctx.s('runtime.signed') : ctx.s('runtime.sign')}
        </button>
      </div>
    );
  return (
    <div className="ff">
      <label htmlFor={id} className="ff-label">
        {label}
      </label>
      {type === 'text' ? <textarea id={id} rows={3} value={value ?? ''} onChange={(e) => set(e.target.value)} /> : <input id={id} type="text" value={value ?? ''} onChange={(e) => set(e.target.value)} />}
    </div>
  );
}

const Form = (props: NodeProps) => (props.ctx.api.kind === 'records' ? <RecordsForm {...props} /> : <MockForm {...props} />);
const MockForm = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const [values, setValues] = useState<Record<string, any>>({});
  useHoldPopups(Object.keys(values).length > 0); // ADR 036 and f-app-language: typed input lives in this page only
  const enabled = p.command ? ctx.api.decide('command', p.command) : true;
  const title = p.title ?? '';
  return (
    <form className="block form" aria-label={title || node.id} data-node={node.id} onSubmit={(e) => e.preventDefault()}>
      {title && <h2>{title}</h2>}
      {p.layout.map((g: any, gi: number) => {
        const fields = g.fields.filter((f: any) => typeof f === 'string' || !f.show_if || celBool(f.show_if, { form: values }));
        const inner = (
          <div className="form-grid" style={{ gridTemplateColumns: `repeat(${g.columns ?? 1}, minmax(0, 1fr))` }}>
            {fields.map((f: any) => (
              <FormField key={fieldOf(f)} id={`${node.id}-${fieldOf(f)}`} f={f} meta={p.fields_meta?.[fieldOf(f)]} value={values[fieldOf(f)]} set={(v) => setValues({ ...values, [fieldOf(f)]: v })} ctx={ctx} />
            ))}
          </div>
        );
        return g.group ? (
          <div key={gi} role="group" aria-label={g.group} className="form-group">
            <h3>{g.group}</h3>
            {inner}
          </div>
        ) : (
          <div key={gi}>{inner}</div>
        );
      })}
      {p.mode === 'filter' ? (
        <button type="button" className="btn">
          {ctx.s('form.filters')}
        </button>
      ) : (
        <button type="button" className="btn primary" aria-disabled={enabled ? undefined : true} onClick={() => enabled && p.command && ctx.run({ kind: 'command', command: p.command, label: '', args: p.args })}>
          {p.submit_label ?? ctx.s(`command.${p.command}`, ctx.s('form.submit'))}
        </button>
      )}
    </form>
  );
};

const Tile = (props: NodeProps) => (props.ctx.api.kind === 'records' ? <RecordsTile {...props} /> : <MockTile {...props} />);
const MockTile = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const hint = useTileHint(p.hint);
  const row = (ctx.scope.item as Row) ?? bindingResult(p, ctx).rows[0];
  if (!row) return null;
  const value = getPath(row, p.value);
  const label = p.label_field ? String(getPath(row, p.label_field)) : p.label;
  const flagged = p.threshold?.danger && celBool(p.threshold.danger, { value }) ? 'danger' : p.threshold?.warn && celBool(p.threshold.warn, { value }) ? 'warning' : 'neutral';
  const tone = tileTone(flagged, p.tone);
  // G-PCL-9: the label above the value when the theme says so (reading order follows the drawing order)
  const labelFirst = ctx.theme['tile.label.placement'] === 'before';
  const labelEl = <span className="tile-label">{label}</span>;
  const caption = captionText(p, row, ctx.locale, formatOptions(ctx));
  const body = (
    <>
      {p.icon ? <Icon name={p.icon} size={24} /> : null}
      {labelFirst ? labelEl : null}
      <span className="tile-value">{formatValue(value, p.format, ctx.locale, formatOptions(ctx))}</span>
      {labelFirst ? null : labelEl}
      {caption ? <span className="tile-caption">{caption}</span> : null}
      {flagged !== 'neutral' && <span className="tile-flag">{ctx.s('runtime.attention')}</span>}
    </>
  );
  return (
    <section aria-label={label} className="block tile" data-icon-placement={ctx.theme['tile.icon.placement']} data-label-placement={ctx.theme['tile.label.placement']} data-node={node.id} data-tone={tone} style={tileAccent(tone)} {...hintSection(hint, !!p.route)}>
      {p.route ? (
        <a href={toHash(p.route.route, evalScope(p.route.args, ctx))} {...hintLink(hint)}>
          {body}
        </a>
      ) : (
        body
      )}
      <TileHint {...hint} />
    </section>
  );
};

function dayKey(iso: string) {
  return iso.slice(0, 10);
}
const Calendar = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const res = bindingResult(p, ctx);
  const views: string[] = p.views ?? ['agenda'];
  const [view, setView] = useState(() => initialView(views, p.view));
  const cur = views.includes(view) ? view : initialView(views, p.view);
  const ev = p.event;
  const days = [...new Set(res.rows.map((r) => dayKey(getPath(r, ev.start))))].sort();
  const label = (r: Row) => `${formatValue(getPath(r, ev.start), 'time', ctx.locale)}–${formatValue(getPath(r, ev.end), 'time', ctx.locale)} ${getPath(r, ev.title)}${ev.resource ? ` · ${getPath(r, ev.resource)}` : ''}`;
  const canCreate = p.create && ctx.api.decide('command', p.create.command);
  let body: ReactNode;
  if (cur === 'resources') {
    const resources = [...new Set(res.rows.map((r) => String(getPath(r, ev.resource))))].sort();
    body = (
      <div className="tbl-wrap">
        <table className="tbl cal-res">
          <thead>
            <tr>
              <th scope="col">{ctx.s('calendar.resources')}</th>
              {days.map((d) => (
                <th key={d} scope="col">
                  {formatValue(d, 'date', ctx.locale)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {resources.map((rs) => (
              <tr key={rs}>
                <th scope="row">{rs}</th>
                {days.map((d) => (
                  <td key={d}>{res.rows.filter((r) => String(getPath(r, ev.resource)) === rs && dayKey(getPath(r, ev.start)) === d).map((r) => `${formatValue(getPath(r, ev.start), 'time', ctx.locale)} ${getPath(r, ev.title)}`).join(', ')}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  } else {
    body = (
      <div className={cur === 'week' ? 'cal-week' : 'cal-agenda'}>
        {days.map((d) => (
          <div key={d} className="cal-day">
            <h3>{formatValue(d, 'date', ctx.locale)}</h3>
            <ul>
              {res.rows
                .filter((r) => dayKey(getPath(r, ev.start)) === d)
                .map((r) => (
                  <li key={r.id} className="cal-event">
                    {label(r)}
                  </li>
                ))}
            </ul>
          </div>
        ))}
      </div>
    );
  }
  return (
    <div className="block calendar" data-node={node.id}>
      {p.title && <h2>{p.title}</h2>}
      <div className="cal-bar">
        {views.length > 1 && (
          <div role="group" aria-label={ctx.s('calendar.view')} className="seg">
            {views.map((v) => (
              <button key={v} type="button" aria-pressed={v === cur} onClick={() => setView(v)}>
                {ctx.s(`calendar.${v}`)}
              </button>
            ))}
          </div>
        )}
        {canCreate && (
          <button type="button" className="btn primary" onClick={() => ctx.run({ kind: 'command', command: p.create.command, label: '' })}>
            {ctx.s('calendar.new')}
          </button>
        )}
      </div>
      {body}
    </div>
  );
};

// G-PCA-10: a notice's actions (a dashboard's "see the charts") are drawn after its text, as page-header draws its own.
// a countdown changes every minute: read when reached, not said each time (`still`)
const Notice = ({ node, ctx }: NodeProps) => (
  <div role={node.props.still ? 'note' : 'status'} className="block notice" data-node={node.id} data-reason={node.props.reason?.code} data-tone={node.props.tone === 'info' || node.props.tone === 'warning' ? node.props.tone : undefined}>
    {node.props.label}
    {(node.actions ?? []).length > 0 && (
      <div className="row-actions">
        {node.actions.map((a: DocAction, i: number) => (
          <ActionButton key={i} a={a} ctx={ctx} />
        ))}
      </div>
    )}
  </div>
);
const Fallback = ({ node, ctx }: NodeProps) => (
  <div role="status" className="block notice" data-node={node.id} data-fallback="unknown-block">
    {ctx.s('notice.unknown_block')}
  </div>
);

/** Controls over records lists only: the mock data door has no typed filters or saved views. */
const recordsOnly = (C: (p: NodeProps) => ReactNode) => (props: NodeProps) => (props.ctx.api.kind === 'records' ? <C {...props} /> : null);

const ALL_BLOCKS: Registry['blocks'] = {
  'table@2': Table,
  'table@1': Table,
  'detail@1': Detail,
  'form@2': Form,
  'form@1': Form,
  'tile@1': Tile,
  'calendar@1': (props: NodeProps) => (props.ctx.api.kind === 'records' ? <RecordsCalendar {...props} /> : <Calendar {...props} />),
  'notice@2': recordsOnly(timed(Notice, useMeta)),
  'notice@1': Notice,
  'filter-bar@1': recordsOnly(foldOnPhone(FilterBar)),
  'filter-panel@1': recordsOnly(FilterPanel),
  'timeframe@1': recordsOnly(Timeframe),
  'chart@1': recordsOnly(ChartBlock),
  'bulk-bar@1': recordsOnly(BulkBar),
  'import@1': recordsOnly(ImportBlock),
  'weekly-grid@1': recordsOnly(WeeklyGrid),
  'chooser@1': Chooser,
  'media@1': Media,
  'saved-views@1': recordsOnly(SavedViews),
  'history@1': recordsOnly(HistoryBlock),
  'settings@1': recordsOnly(SettingsBlock),
  'route-form@2': recordsOnly(RouteFormBlock),
  'inbox@1': InboxBlock,
  'onboarding@1': OnboardingBlock,
  'route-form@1': recordsOnly(RouteFormBlock),
  'directory@1': recordsOnly(DirectoryBlock),
  'page-header@1': PageHeader,
  'widget-card@1': WidgetCard,
  'mode-switch@1': ModeSwitch,
  'order@1': recordsOnly(OrderBlock),
  'media-card@1': recordsOnly(MediaCards),
  'compare@1': recordsOnly(CompareBlock),
  'contact-proof@1': recordsOnly(ContactProofBlock),
  'quiz@1': recordsOnly(QuizBlock),
  'board@1': recordsOnly(BoardBlock),
  'video-call@1': recordsOnly(VideoCall),
};

/**
 * The fallback rule for a block that cannot draw what it was sent (a prop value of a shape it does not know): it
 * shows the safety net in its place and the rest of the screen still renders. Never an error screen.
 */
class Safe extends Component<{ C: ComponentType<NodeProps>; props: NodeProps }, { failed: boolean; seen: unknown[] }> {
  state = { failed: false, seen: Safe.inputs(this.props) };
  /** What the block draws from: a new node, document or page data (another record, a refresh) is a fresh try. */
  static inputs(p: { props: NodeProps }): unknown[] {
    return [p.props.node, p.props.ctx.doc, p.props.ctx.data];
  }
  static getDerivedStateFromProps(p: { props: NodeProps }, st: { failed: boolean; seen: unknown[] }) {
    const now = Safe.inputs(p);
    return now.every((x, i) => x === st.seen[i]) ? null : { failed: false, seen: now };
  }
  static getDerivedStateFromError() {
    return { failed: true };
  }
  /** The safety net hides the crash from the window: it is reported here (k-client-diagnostics, rev6 kmob #265). */
  componentDidCatch(e: unknown) {
    reportCrash(e);
  }
  render() {
    const { C, props } = this.props;
    return this.state.failed ? <Fallback {...props} /> : <C {...props} />;
  }
}
const safe = (C: ComponentType<NodeProps>) => (props: NodeProps) => <Safe C={C} props={props} />;

/** The registry of a build: only the blocks its manifest declares. */
export function webRegistry(blocks: string[]): Registry {
  return {
    platform: 'web',
    blocks: Object.fromEntries(blocks.filter((b) => b in ALL_BLOCKS).map((b) => [b, safe(ALL_BLOCKS[b])])),
    primitives: { stack: Stack, grid: Grid, split: Split, tabs: Tabs, region: Region, repeat: Repeat },
    Fallback,
  };
}
export const WEB_BLOCKS = Object.keys(ALL_BLOCKS);
