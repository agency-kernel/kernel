// What every native block shares: the theme reader and base pieces (from the native registry, so the look stays one),
// the records data hook with its loading, empty and error states, a formatted value, and the row command button.
// Styling reads theme tokens only (`useT`): when the native theme lands (native/src/theme), `useT` is the one place
// that changes. No DOM here: React Native components only.
import { useEffect, useState, type ReactNode } from 'react';
import { ActivityIndicator, Pressable, View } from 'react-native';
import { Text } from '../text.tsx';
import { actionOffered, celBool, evalArgs, formatHref, formatOf, formatValue, iconFor, pillTone, toneValue, withControls, type EntityMeta, type QueryResult, type RecordsApi, type Row } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';
import { bindingArgs, readTick, useWordedMeta, type RenderCtx } from '@s4/runtime/host';
import { Btn, Icon, Link, Txt, useT, WithIcon } from '../registry.tsx';
import { pillBox } from '../button-shape.ts';
import { formatOptions, reasonText, unavailableText } from './records/logic.ts';

export { ActionBtn, Btn, Card, H, Icon, Link, RowActions, scopeArgs, TileIcon, Txt, useT, WithIcon } from '../registry.tsx';

export type Records = { res: QueryResult & { total?: number; more?: boolean }; loading: boolean; error: ReasonCode | null };
const EMPTY: QueryResult = { rows: [], can: {} };
/** A records API that could not be reached at all (no answer, not a refusal). */
export const UNREACHABLE: ReasonCode = { code: 'network.unreachable', params: {} };

/**
 * What a block asks the records API: its query and args, as the shared live hook (`useBinding`) builds them: the
 * block's fixed args, its list controls in `extra`, then the page record's narrowing (`filter_from`, G81), which no
 * control replaces (`bindingArgs`). A query given here (a picker's, an action input's) is another list: only `extra`.
 * Null when nothing is asked: no records door, no query, a page data entry (`source`), or a narrowing value still
 * empty (never the list unfiltered).
 */
export function recordsRequest(props: Record<string, any>, ctx: RenderCtx, extra?: Record<string, string>, query?: string): { q: string; args: Record<string, string> } | null {
  const q: string | undefined = query ?? props.query;
  if (ctx.api.kind !== 'records' || !q || (typeof props.source === 'string' && !query)) return null;
  const args = query ? withControls({}, extra) : bindingArgs(props, ctx, extra);
  return args && { q, args };
}

/**
 * A block's data on the records API, read through `recordsRequest` (the shared live hook's args) and again after every
 * command (`ctx.tick`). Unlike the shared `useBinding`, a failed read is an error state (the refusal's reason, or
 * unreachable), never an endless loading one. A page data entry (`source`) and the mock door answer at once, as
 * `useBinding` does; a block narrowed by an empty record value lists nothing and asks nothing.
 */
export function useRecords(props: Record<string, any>, ctx: RenderCtx, extra?: Record<string, string>, query?: string): Records {
  const req = recordsRequest(props, ctx, extra, query);
  const key = JSON.stringify([req, readTick(ctx)]);
  const [st, setSt] = useState<{ key: string; res: Records['res']; error: ReasonCode | null } | null>(null);
  useEffect(() => {
    if (!req) return;
    let on = true;
    (ctx.api as RecordsApi)
      .query(req.q, req.args)
      .then((res) => on && setSt({ key, res, error: res.error ?? null }))
      .catch(() => on && setSt({ key, res: EMPTY, error: UNREACHABLE }));
    return () => {
      on = false;
    };
  }, [key]);
  if (!req) {
    const res: QueryResult = typeof props.source === 'string' ? (ctx.data[props.source] ?? EMPTY) : EMPTY;
    // G-UX-1: a page data entry still being fetched is loading, not empty
    return { res, loading: typeof props.source === 'string' && !!ctx.pageLoading, error: res.error ?? null };
  }
  const fresh = st?.key === key;
  return { res: fresh ? st!.res : EMPTY, loading: !fresh, error: fresh ? st!.error : null };
}

/** The entity metadata of a query's entity (labels, options, states), from the records API; null elsewhere. */
export function useMeta(ctx: RenderCtx, query: string | undefined, entity?: string): EntityMeta | null {
  const a: any = ctx.api;
  const ent: string | undefined = entity ?? (a?.kind === 'records' && query ? a.queries?.[query]?.entity : undefined);
  const [m, setM] = useState<EntityMeta | null>(null);
  useEffect(() => {
    let on = true;
    if (ent && a?.kind === 'records') a.meta(ent).then((x: EntityMeta | null) => on && setM(x)).catch(() => on && setM(null));
    return () => {
      on = false;
    };
  // a refused meta is not kept: the page's Retry (ctx.tick) asks again; a kept one costs no request (rev6 #223)
  }, [ent, ctx.tick]);
  // G-PCL-16: in a drawer, the values of the entity its opening list shows read as that list words them
  return useWordedMeta(m, ent);
}

/** Whether the metadata of a query's entity was asked for and answered, given or refused (nothing to ask: true). */
export function useMetaAsked(ctx: RenderCtx, query: string | undefined): boolean {
  const a: any = ctx.api;
  const ent: string | undefined = a?.kind === 'records' && query ? a.queries?.[query]?.entity : undefined;
  const [asked, setAsked] = useState(false);
  useEffect(() => {
    if (ent) void a.meta(ent).catch(() => null).then(() => setAsked(true));
  }, [ent]);
  return asked || !ent;
}

/**
 * The three states a data block shows instead of its content: loading (busy, a spinner), empty (the block's or the
 * document's empty text) and error (the refusal's reason as an alert). Each carries a test id for the parity run.
 */
export function BlockState({ kind, ctx, text, icon, title }: { kind: 'loading' | 'empty' | 'error'; ctx: RenderCtx; text?: string; icon?: string; title?: string }) {
  const th = useT();
  if (kind === 'loading')
    return (
      // G-UX-1: a status with the visible "Loading" text beside the spinner, as on the web
      <View aria-busy role="status" testID="block-loading" style={{ minHeight: th.control, flexDirection: 'row', alignItems: 'center', gap: th.space(2) }}>
        <ActivityIndicator color={th.c('brand.primary')} />
        <Txt style={{ color: th.c('text.muted') }}>{ctx.s('state.loading', 'Loading')}</Txt>
      </View>
    );
  if (kind === 'empty')
    return (
      // G-PCL-4: a list's own icon and title above its line, when it gives them
      <View testID="block-empty" style={{ paddingVertical: th.space(3), gap: th.space(1), alignItems: icon || title ? 'center' : undefined }}>
        {icon ? <View testID={`empty-icon-${icon}`}><Icon name={icon} size={32} /></View> : null}
        {title ? <View testID="empty-title"><Txt role="heading" style={{ fontWeight: '600' }}>{title}</Txt></View> : null}
        <Txt style={{ color: th.c('text.muted') }}>{text ?? ctx.s('table.empty')}</Txt>
      </View>
    );
  return (
    <View role="alert" testID="block-error" style={{ paddingVertical: th.space(3), gap: th.space(2), alignItems: 'flex-start' }}>
      <Txt style={{ color: th.c('status.danger') }}>{text ?? ctx.s('state.error', 'This cannot be shown right now.')}</Txt>
      {/* G37: read the block again */}
      {ctx.refresh ? (
        <Pressable role="button" testID="block-retry" onPress={ctx.refresh} style={{ paddingVertical: th.space(1), paddingHorizontal: th.space(3), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius }}>
          <Txt>{ctx.s('state.retry', 'Retry')}</Txt>
        </Pressable>
      ) : null}
    </View>
  );
}
/** The error state of a failed read: the refusal's reason text (screen strings, else the pack's texts, else the
 *  general error text: a code with no text, such as an unreachable server, is never shown raw). */
export function ErrorState({ ctx, error, meta }: { ctx: RenderCtx; error: ReasonCode; meta?: EntityMeta | null }) {
  return <BlockState kind="error" ctx={ctx} text={reasonText(ctx.s, meta ?? null, error.code, error.params as Record<string, string>, ctx.s('state.error', 'This cannot be shown right now.'))} />;
}

/**
 * A value drawn in its format: pills in their tone's colour, a mail or phone value as a link, everything else
 * as its text. `text` replaces the registry's text (an option's label), not the drawing. Anything unknown renders as plain text: the fallback rule.
 */
export function Formatted({ v, format, ctx, tones, icons, zone, text }: { v: unknown; format: string | undefined; ctx: RenderCtx; tones?: unknown; icons?: unknown; zone?: string; text?: string }) {
  const th = useT();
  const o = formatOptions(ctx.doc, tones, zone);
  const shown = text ?? formatValue(v, format, ctx.locale, o);
  const f = formatOf(format);
  if (!f || v === null || v === undefined || v === '') return <Txt>{shown}</Txt>;
  if (f.render === 'pill') {
    const color = toneValue(pillTone(v, o), th.t);
    // G-PCL-6: a value the column's icon map names is an outlined pill, its icon before its text, all in its tone
    const icon = iconFor(icons, v);
    if (icon)
      return (
        <View testID={`pill-icon-${icon}`} style={{ flexDirection: 'row', alignItems: 'center', alignSelf: 'flex-start', gap: 4, borderWidth: 1, borderColor: color, borderRadius: th.radius, paddingHorizontal: th.space(2), paddingVertical: 2 }}>
          <Icon name={icon} size={14} color={color} />
          <Txt style={{ fontSize: th.small, fontWeight: '600', color }}>{shown}</Txt>
        </View>
      );
    const word = <Txt style={{ fontSize: th.small, fontWeight: '600', color }}>{shown}</Txt>;
    const box = pillBox(th.t, pillTone(v, o));
    return box ? <View style={box}>{word}</View> : word;
  }
  if (f.render === 'mailto' || f.render === 'tel') {
    const href = formatHref(format, v);
    if (href) return <Link ctx={ctx} to={{ href }}>{shown}</Link>;
  }
  return <Txt>{shown}</Txt>;
}

/**
 * A row's command: enabled by the row's own flag (`row.can`), else disabled with the reason beside it. With `form`, it
 * opens the command's form route; with `input`, it asks one value among a query's rows first; with `confirm`, it asks
 * once more inline (no browser dialog on native). A route action is a link to its form.
 */
/** Whether an action's presentation rules hold: `show_if` (over the row and the page scope), and a command the row
 *  refuses is not one that hides then (`when_unavailable: hide`, G-PCL-3); the server still decides. */
export const shownFor = (a: { show_if?: string; command?: string; when_unavailable?: string }, ctx: RenderCtx, row: Row) => (!a.show_if || celBool(a.show_if, { ...ctx.scope, row })) && actionOffered(a, row);

export function RowAction({ a, ctx, row, meta }: { a: any; ctx: RenderCtx; row: Row; meta?: EntityMeta | null }) {
  const th = useT();
  const [step, setStep] = useState<'idle' | 'confirm' | 'input'>('idle');
  const enabled = row.can?.[a.command] === true;
  const opts = useRecords({}, ctx, {}, step === 'input' && a.input ? a.input.query : undefined).res.rows;
  if (!shownFor(a, ctx, row)) return null;
  if (a.kind === 'route') return <Link ctx={ctx} to={{ route: a.route, args: evalArgs(a.args, { ...ctx.scope, row }) }}>{a.label}</Link>;
  const why = enabled ? null : unavailableText(ctx.s, meta, row);
  if (step === 'confirm')
    return (
      <View role="group" aria-label={a.label} style={{ gap: th.space(1) }}>
        <Txt>{a.confirm?.text ?? a.label}</Txt>
        <View style={{ flexDirection: 'row', gap: th.space(2) }}>
          <Btn label={a.label} danger={a.confirm?.danger} primary={!a.confirm?.danger} onPress={() => (setStep('idle'), ctx.run(a, { row }))} />
          <Btn label={ctx.s('action.back', 'Back')} onPress={() => setStep('idle')} />
        </View>
      </View>
    );
  if (step === 'input')
    return (
      <View role="group" aria-label={a.input.prompt ?? a.label} style={{ gap: th.space(1) }}>
        <Txt>{a.input.prompt ?? a.label}</Txt>
        <View role="radiogroup" style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
          {opts.map((o: Row) => (
            <Btn key={String(o[a.input.value])} role="radio" label={String(o[a.input.label])} onPress={() => (setStep('idle'), ctx.run(a, { row, input: { [a.input.field]: String(o[a.input.value]) } } as any))} />
          ))}
        </View>
        <Btn label={ctx.s('action.back', 'Back')} onPress={() => setStep('idle')} />
      </View>
    );
  const press = () => {
    if (!enabled) return;
    if (a.form) return ctx.navigate(a.form.route, evalArgs(a.form.args, { ...ctx.scope, row }));
    if (a.input) return setStep('input');
    if (a.confirm) return setStep('confirm');
    ctx.run(a, { row });
  };
  return (
    <View style={{ gap: 2 }}>
      <Btn label={a.label} disabled={!enabled} danger={a.confirm?.danger} tone={a.tone} onPress={press} />
      {why ? <Text style={{ color: th.c('text.muted'), fontSize: th.small, fontFamily: th.family }}>{why}</Text> : null}
    </View>
  );
}
export { Section } from '../registry.tsx';
