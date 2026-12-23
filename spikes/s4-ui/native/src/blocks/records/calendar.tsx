// `calendar@1` on the records API, native: agenda (a week as a list of days, the phone view), week (the seven days,
// each with its items) and month (a seven-column grid), for any entity with a start. Each layer is its own query
// read over the window by a typed range filter on its start (the list contract); items sit on the wall days they cover
// in their own zone (calendar-logic.ts); layers can be shown or hidden; an item leads to its `item_route`. Same props
// as the web block (schema/src/blocks/calendar.ts).
import { useState } from 'react';
import { View } from 'react-native';
import { evalArgs, formatValue, readWindow, startTypeOf, toneValue, type Row } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { BlockState, Btn, Card, ErrorState, H, Link, Txt, useMeta, useRecords, useT, type Records } from '../kit.tsx';
import { daysOf, entryText, MAIN, onDay, place, shifted, validDay, viewsOf, type Layer, type Placed } from './calendar-logic.ts';
import { reasonText } from './logic.ts';
import { endFilterable, layerParams } from '../../../../web/src/calendar-views.ts';

const today = () => new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());

export function layersOf(p: any): Layer[] {
  return [{ id: MAIN, label: p.layer_label ?? p.title, query: p.query, event: p.event, zone_field: p.zone_field, item_route: p.item_route }, ...((p.layers as Layer[] | undefined) ?? [])];
}

export function NativeRecordsCalendar({ node, ctx }: NodeProps) {
  const p = node.props;
  const [chosen, setView] = useState('');
  const { view } = viewsOf(p.views, chosen);
  const [anchor, setAnchor] = useState(() => validDay(ctx.state.calendar_day) ?? validDay((ctx.scope.params as any)?.day) ?? today());
  const layers = layersOf(p);
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set(layers.filter((l) => l.default_on === false).map((l) => l.id)));
  const [picks, setPicks] = useState<Record<string, string>>(() => Object.fromEntries(layers.filter((l) => l.choose).map((l) => [l.id, l.choose!.value ?? ''])));
  const days = daysOf(view, anchor);
  // One read per layer, in the document's fixed order (the layer list never changes for a mounted block). A start field
  // of type `date` is read with dates (G69): on a records API each layer, the block's own items included, waits for its
  // entity's metadata to know the type (no refused first read).
  const metas = layers.map((l) => useMeta(ctx, l.id === MAIN ? p.query : l.query));
  const records = (ctx.api as any)?.kind === 'records';
  const reads = layers.map((l, i) => {
    // The range and the zone pick as the web block reads them (`or_empty` keeps the items of no zone, G-PCB-7).
    const range = readWindow(days[0], days[days.length - 1], startTypeOf(metas[i], l.event.start));
    // G-PCC-PW16: a layer with an end is read by overlap with the window, its end bound typed as its end field takes it;
    // by its start as before when its list cannot filter on that end (the kernel would refuse the whole read)
    if (l.id !== MAIN && l.event.end && endFilterable(metas[i], l.event.end)) Object.assign(range, { end: { field: l.event.end, from: readWindow(days[0], days[days.length - 1], startTypeOf(metas[i], l.event.end)).from } });
    const props = !metas[i] && records ? {} : l.id === MAIN ? p : { query: l.query, args: l.args };
    return useRecords(props, ctx, { ...layerParams(l.event.start, range, l.choose, picks[l.id]), sort: l.event.start, limit: '200' });
  });
  return (
    <CalendarView
      node={node}
      ctx={ctx}
      reads={reads}
      view={view}
      setView={setView}
      anchor={anchor}
      setAnchor={setAnchor}
      today={today}
      hidden={hidden}
      toggle={(id) => setHidden((h) => { const n = new Set(h); if (n.has(id)) n.delete(id); else n.add(id); return n; })}
      picks={picks}
      pick={(id, v) => setPicks((c) => ({ ...c, [id]: v }))}
    />
  );
}

/** The calendar as drawn from its reads and choices (no fetching): what the unit tests render. */
export function CalendarView({ node, ctx, reads, view, setView, anchor, setAnchor, today: now, hidden, toggle, picks, pick }: { node: any; ctx: RenderCtx; reads: Records[]; view: string; setView(v: string): void; anchor: string; setAnchor(d: string): void; today(): string; hidden: ReadonlySet<string>; toggle(id: string): void; picks: Record<string, string>; pick(id: string, v: string): void }) {
  const p = node.props;
  const th = useT();
  const { views } = viewsOf(p.views, view);
  const layers = layersOf(p);
  const days = daysOf(view, anchor);
  const placed = place(layers, (i) => reads[i]?.res.rows ?? [], hidden, days);
  const loading = reads.some((x) => x.loading);
  const error = reads[0]?.error;
  const more = reads.reduce((n, x) => n + Math.max(0, (x.res.total ?? 0) - x.res.rows.length), 0) > 0;
  const month = anchor.slice(0, 7);
  const entry = (x: Placed) => {
    const label = entryText(x, ctx.s('calendar.continued', 'continued'));
    const style = { borderLeftWidth: 3, borderLeftColor: toneValue(x.tone, th.t), paddingLeft: th.space(2), paddingVertical: th.space(1) };
    return (
      <View key={`${x.key}:${x.day}`} role="listitem" testID={`event-${x.l.id}-${String(x.r.id)}`} style={style}>
        {x.l.item_route ? <Link ctx={ctx} to={{ route: x.l.item_route.route, args: evalArgs(x.l.item_route.args, { ...ctx.scope, row: x.r as Row }) }}>{label}</Link> : <Txt>{label}</Txt>}
      </View>
    );
  };
  const title =
    view !== 'month'
      ? `${formatValue(days[0], 'date', ctx.locale)} – ${formatValue(days[6], 'date', ctx.locale)}`
      : new Intl.DateTimeFormat(ctx.locale, { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(Date.parse(`${month}-01T00:00:00Z`));
  let body;
  if (error) body = <ErrorState ctx={ctx} error={error} />;
  else if (loading && placed.length === 0) body = <BlockState kind="loading" ctx={ctx} />;
  else if (view === 'month')
    body = (
      <View role="list" style={{ flexDirection: 'row', flexWrap: 'wrap' }}>
        {days.map((d) => (
          <View key={d} role="listitem" aria-label={formatValue(d, 'date', ctx.locale)} style={{ width: `${100 / 7}%`, minHeight: 56, borderWidth: 0.5, borderColor: th.c('surface.border'), padding: 2, opacity: d.slice(0, 7) !== month ? 0.5 : 1 }}>
            <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{String(Number(d.slice(8)))}</Txt>
            <View role="list">{onDay(placed, d).map(entry)}</View>
          </View>
        ))}
      </View>
    );
  else {
    const shown = days.filter((d) => view === 'week' || onDay(placed, d).length > 0);
    body =
      shown.length === 0 ? (
        <BlockState kind="empty" ctx={ctx} text={ctx.s('calendar.empty', 'No items in this range.')} />
      ) : (
        <View role="list" style={{ gap: th.space(2) }}>
          {shown.map((d) => (
            <View key={d} role="listitem" testID={`day-${d}`} style={{ gap: th.space(1) }}>
              <H level={3}>{formatValue(d, 'date', ctx.locale)}</H>
              <View role="list">{onDay(placed, d).map(entry)}</View>
            </View>
          ))}
        </View>
      );
  }
  return (
    <Card>
      <View testID={`node-${node.id}`} aria-busy={loading || undefined} style={{ gap: th.space(2) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {layers.length > 1 ? (
          <View role="group" aria-label={ctx.s('calendar.layers', 'Shown')} style={{ gap: th.space(1) }}>
            {layers.map((l, i) => {
              // an extra layer whose read was refused says so beside its toggle (the main layer's refusal is the body)
              const refused = i > 0 && !hidden.has(l.id) ? reads[i]?.error : null;
              return (
                <View key={l.id} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1), alignItems: 'center' }}>
                  <Btn role="button" label={l.label ?? l.id} pressed={!hidden.has(l.id)} onPress={() => toggle(l.id)} />
                  {l.choose && !hidden.has(l.id)
                    ? ['', ...l.choose.options].map((o) => <Btn key={o} role="radio" label={o || ctx.s('table.all', 'All')} pressed={(picks[l.id] ?? '') === o} onPress={() => pick(l.id, o)} />)
                    : null}
                  {refused ? (
                    <View role="status" testID={`layer-refused-${l.id}`}>
                      <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{reasonText(ctx.s, null, refused.code, refused.params as Record<string, string>, ctx.s('state.error', 'This cannot be shown right now.'))}</Txt>
                    </View>
                  ) : null}
                </View>
              );
            })}
          </View>
        ) : null}
        {views.length > 1 ? (
          <View role="group" aria-label={ctx.s('calendar.view')} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
            {views.map((v) => (
              <Btn key={v} label={ctx.s(`calendar.${v}`)} pressed={v === view} onPress={() => setView(v)} />
            ))}
          </View>
        ) : null}
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
          <Btn label={ctx.s('calendar.prev', 'Previous')} onPress={() => setAnchor(shifted(view, anchor, -1))} />
          <Btn label={ctx.s('calendar.today', 'Today')} onPress={() => setAnchor(now())} />
          <Btn label={ctx.s('calendar.next', 'Next')} onPress={() => setAnchor(shifted(view, anchor, 1))} />
        </View>
        <Txt style={{ fontWeight: '600' }}>{title}</Txt>
        {body}
        {more ? <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{ctx.s('calendar.more', 'Not every item in this range is shown.')}</Txt> : null}
      </View>
    </Card>
  );
}
