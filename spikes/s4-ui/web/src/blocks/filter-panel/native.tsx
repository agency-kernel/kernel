// `filter-panel@1` on native: the same widgets as the web renderer from the same logic, as toggle buttons (chips,
// presets, yes/no, a reference's options), two day inputs (`YYYY-MM-DD`) for a range and a text input (G-PCA-17).
// Applied on change; typed text when it is submitted or left.
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../../../native/src/text.tsx';
import { countText, interpolate, stateKey, type Row } from '@s4/runtime';
import { useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { metaFor, targetEntity, useLinkedMetas, useServedValues, useTargetMeta } from './hooks.ts';
import { textHint, activeCount, fieldOf, filterOf, optionsOf, presetKey, presetsOf, held, readsValues, servedName, shown, splitMore, startOf, stateOf, wireType, withLocked, withLockedFilter, yesNoKey, assign, type PanelField, type PanelState, type PanelValue, type Preset } from './logic.ts';

function presetLabel(ctx: RenderCtx, p: Preset): string {
  if (typeof p === 'string') return ctx.s(`filter.span.${p}`, p);
  return interpolate(ctx.s(`filter.panel.${p.span}`, p.span === 'last_days' ? 'Last {n} days' : 'Next {n} days'), { n: String(p.n) });
}

function Chip({ on, label, onPress }: { on: boolean; label: string; onPress: () => void }) {
  const th = useT();
  return (
    <Pressable
      role="button"
      aria-pressed={on}
      onPress={onPress}
      style={{
        minHeight: th.control,
        minWidth: 44,
        paddingHorizontal: th.space(3),
        borderRadius: parseFloat(th.t['radius.pill'] ?? '') || th.radius,
        borderWidth: 1,
        borderColor: on ? 'transparent' : th.c('surface.border'),
        backgroundColor: on ? th.c('brand.primary') : th.c('surface.base'),
        justifyContent: 'center',
      }}
    >
      <Text style={{ color: on ? th.c('brand.onPrimary') : th.c('text.default'), fontSize: th.font, fontFamily: th.family }}>{label}</Text>
    </Pressable>
  );
}

function Group({ name, field, kind, children }: { name: string; field: string; kind: string; children: ReactNode }) {
  const th = useT();
  return (
    <View role="group" aria-label={name} testID={`fp-${field}-${kind}`} style={{ gap: th.space(1) }}>
      <Text style={{ color: th.c('text.muted'), fontSize: th.small, fontFamily: th.family }}>{name}</Text>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>{children}</View>
    </View>
  );
}

/** G-PCA-17: typed text, sent on submit or when the input is left; a value cleared from outside shows at once. */
function TextWidget({ name, field, op, value, set, style, ctx, fixed }: { name: string; field: string; op?: string; value: string; set: (v: PanelValue) => void; style: any; ctx: RenderCtx; fixed?: boolean }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const apply = () => draft.trim() !== value.trim() && set({ value: draft.trim() });
  return (
    <Group name={name} field={field} kind="text">
      <TextInput aria-label={name} placeholder={ctx.s(...textHint(op))} value={draft} editable={!fixed} aria-disabled={fixed || undefined} onChangeText={setDraft} onSubmitEditing={apply} onBlur={apply} style={style} />
    </Group>
  );
}

function Widget({ f, v, set, ctx, meta, entity, fixed }: { f: PanelField; v: PanelValue; set: (v: PanelValue) => void; ctx: RenderCtx; meta: any; entity?: string; fixed?: boolean }) {
  const th = useT();
  const rows = useBinding({}, ctx, {}, f.query).res.rows as Row[];
  const fm = shown(f, meta);
  const read = useServedValues(ctx, entity, f, !!fm && readsValues(f, fm, meta), held(v), fm?.ref ?? null);
  if (!fm) return null;
  const name = f.label ?? fm.label ?? f.field;
  const input = { minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), color: th.c('text.default'), fontSize: th.font };
  switch (f.kind) {
    case 'chips': {
      const opts = optionsOf(f, fm, meta, rows, read, held(v));
      const values = v.values ?? [];
      if (!opts.length) return null;
      return (
        <Group name={name} field={f.field} kind="chips">
          {opts.map((o) => (
            <Chip key={o.value} on={values.includes(o.value)} label={o.label} onPress={() => set({ values: values.includes(o.value) ? values.filter((x) => x !== o.value) : [...values, o.value] })} />
          ))}
        </Group>
      );
    }
    case 'ref': {
      const opts = optionsOf(f, fm, meta, rows, read, held(v));
      if (!opts.length) return null;
      return (
        <Group name={name} field={f.field} kind="ref">
          {opts.map((o) => (
            <Chip key={o.value} on={v.value === o.value} label={o.label} onPress={() => set({ value: v.value === o.value ? '' : o.value })} />
          ))}
        </Group>
      );
    }
    case 'yes_no': {
      // a boolean, or "has one" over a reference (kept beside a picker on the same field)
      const k = yesNoKey(wireType(fm));
      return (
        <Group name={name} field={f.field} kind="yes_no">
          {(['', 'true', 'false'] as const).map((x) => (
            <Chip key={x} on={(v[k] ?? '') === x} label={x === '' ? ctx.s('filter.any', 'Any') : x === 'true' ? ctx.s('filter.panel.yes', 'Yes') : ctx.s('filter.panel.no', 'No')} onPress={() => set(k === 'present' ? { ...v, present: x } : { value: x })} />
          ))}
        </Group>
      );
    }
    case 'date_range':
      return (
        <Group name={name} field={f.field} kind="date_range">
          <TextInput aria-label={`${name}: ${ctx.s('filter.from', 'From')}`} placeholder="YYYY-MM-DD" value={v.from ?? ''} editable={!fixed} onChangeText={(x) => set({ ...v, from: x })} style={input} />
          <TextInput aria-label={`${name}: ${ctx.s('filter.to', 'To')}`} placeholder="YYYY-MM-DD" value={v.to ?? ''} editable={!fixed} onChangeText={(x) => set({ ...v, to: x })} style={input} />
        </Group>
      );
    case 'presets': {
      const ps = presetsOf(f, meta);
      if (!ps.length) return null;
      return (
        <Group name={name} field={f.field} kind="presets">
          {ps.map((p) => {
            const k = presetKey(p);
            return <Chip key={k} on={v.preset === k} label={presetLabel(ctx, p)} onPress={() => set({ preset: v.preset === k ? '' : k })} />;
          })}
        </Group>
      );
    }
    case 'ranges': {
      // G-PCW-19: named ranges of a number, one pressed at a time (pressed again: none)
      const rs = f.ranges ?? [];
      if (!rs.length) return null;
      return (
        <Group name={name} field={f.field} kind="ranges">
          {rs.map((r, i) => (
            <Chip key={i} on={v.range === String(i)} label={r.label} onPress={() => set({ range: v.range === String(i) ? '' : String(i) })} />
          ))}
        </Group>
      );
    }
    case 'text':
      return <TextWidget name={name} field={f.field} op={f.op} value={v.value ?? ''} set={set} style={input} ctx={ctx} fixed={fixed} />;
    default:
      return null;
  }
}

export function NativeFilterPanel({ node, ctx }: NodeProps) {
  const th = useT();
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
  const [showMore, setShowMore] = useState(false);
  const started = useRef(false);
  const hasLocked = fields.some((f) => f.locked && start[f.field]);
  useEffect(() => {
    if (current === emitted) return;
    setEmitted(current);
    let parsed: unknown = undefined;
    try {
      parsed = current ? JSON.parse(current) : null;
    } catch {}
    const s = stateOf(fields, parsed);
    setCustom(s === null);
    if (s) setPanel(s);
    // a filter set from outside (a saved view, none) keeps the locked ones: they are put back and sent again
    if (s && started.current) lockIn(s);
    if (!s && started.current) lockOutside(parsed);
  }, [current]);
  // the defaults apply on first open, once the fields' types are known; a filter the page already holds stays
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
  if (!targets.length || (ctx.api as any).kind !== 'records' || !fields.length) return null;
  function typeOf(name: string) {
    const f = fields.find((x) => x.field === name);
    return wireType(fieldOf(f ? metaFor(f, meta, linked) : meta, f ? servedName(f) : name));
  }
  // A typed day is applied once it is a whole day (or empty): a half-typed one would be no filter at all.
  function whole(v: PanelValue) {
    return [v.from, v.to].every((d) => !d || /^\d{4}-\d{2}-\d{2}$/.test(d));
  }
  function emit(sent: PanelState) {
    const next = withLocked(fields, sent, start);
    setPanel(next);
    if (!Object.values(next).every(whole)) return;
    const f = filterOf(fields, next, typeOf);
    const json = f ? JSON.stringify(f) : '';
    setEmitted(json);
    setCustom(false);
    for (const t of targets) ctx.setState?.(stateKey.filter(t), json || null);
  }
  const title: string = p.title ?? ctx.s('filter.title', 'Filters');
  const n = activeCount(fields, state, typeOf);
  // Fields past `more_after` fold behind a "More filters" toggle (open while one of them holds a value).
  const { main, more } = splitMore(fields.map((f, i) => ({ f, i })), p.more_after);
  const nMore = activeCount(more.map((x) => x.f), state, typeOf);
  const moreOpen = showMore || nMore > 0;
  const widget = ({ f, i }: { f: PanelField; i: number }) => {
    const w = <Widget key={`${f.field}-${i}`} f={f} v={state[f.field] ?? {}} meta={metaFor(f, meta, linked)} entity={entity} ctx={ctx} fixed={!!f.locked && !!start[f.field]} set={(v) => emit({ ...state, [f.field]: assign(state[f.field], v) })} />;
    if (!f.locked || !start[f.field]) return w;
    // a locked filter shows its value, fixed: a press changes nothing (not a wall: ADR 039 decision 8)
    return (
      <View key={`${f.field}-${i}`} aria-disabled data-locked={f.field} style={{ gap: th.space(1) }}>
        <View pointerEvents="none">{w}</View>
        <Text style={{ color: th.c('text.muted'), fontSize: th.small, fontFamily: th.family }}>{ctx.s('filter.panel.locked', 'Fixed')}</Text>
      </View>
    );
  };
  // Clear empties the panel; with defaults it is Reset, back to them (a locked one never moves)
  const moved = hasStart ? JSON.stringify(filterOf(fields, state, typeOf)) !== JSON.stringify(filterOf(fields, start, typeOf)) : n > 0;
  const moreLabel = ctx.s('filter.panel.more', 'More filters');
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.t['panel.border'] ?? th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.t['panel.background'] ?? th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ color: th.c('text.default'), fontSize: th.font * 1.1, fontWeight: '700', fontFamily: th.family }}>
        {title}
        {n > 0 ? ` · ${countText(ctx, 'filter.panel.count', n, '{n} set')}` : ''}
      </Text>
      {main.map(widget)}
      {more.length > 0 && (
        <Pressable role="button" aria-expanded={moreOpen} onPress={() => setShowMore(!moreOpen)} style={{ minHeight: th.control, justifyContent: 'center' }}>
          <Text style={{ color: th.c('text.default'), fontSize: th.font, fontWeight: '700', fontFamily: th.family }}>
            {moreLabel}
            {nMore > 0 ? ` · ${countText(ctx, 'filter.panel.count', nMore, '{n} set')}` : ''}
          </Text>
        </Pressable>
      )}
      {more.length > 0 && moreOpen && (
        <View role="group" aria-label={moreLabel} style={{ gap: th.space(3) }}>
          {more.map(widget)}
        </View>
      )}
      {custom && <Text role="status">{ctx.s('filter.panel.custom', 'A filter this panel cannot show is in use.')}</Text>}
      {(moved || custom) && <Chip on={false} label={hasStart ? ctx.s('filter.panel.reset', 'Reset') : ctx.s('filter.clear', 'Clear')} onPress={() => emit(start)} />}
    </View>
  );
}
