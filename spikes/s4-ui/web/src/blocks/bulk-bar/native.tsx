// `bulk-bar@1` on native: the same count, actions (with their confirmation and what they ask) and outcome, as
// pressables and text: a listed value is one pressable per option, any other a text box.
import { useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../../../native/src/text.tsx';
import { countText, interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { Check, RefPicker } from '../../../../native/src/blocks/records/inputs.tsx';
import { useBulkBar, useEveryRows } from './hooks.ts';
import { askedValues, dependentsOf, without } from './logic.ts';

export function NativeBulkBar({ node, ctx }: NodeProps) {
  const th = useT();
  const b = useBulkBar(node, ctx);
  const [asking, setAsking] = useState<any>(null);
  const [answers, setAnswers] = useState<Record<string, unknown>>({});
  const [picked, setPicked] = useState<Record<string, string>>({});
  useHoldPopups(Object.keys(answers).length > 0); // ADR 036
  const close = () => (setAsking(null), setAnswers({}), setPicked({}));
  const asked = asking ? b.asks(asking) : [];
  // G-PCW-57: the picked rows a list by row reads; a choice made for another selection is taken back
  const every = asked.filter((x) => x.every).map((x) => x.field);
  const rows = useEveryRows(b, asking, () => (setAnswers((cur) => without(cur, every)), setPicked((cur) => without(cur, every))));
  const ready = asked.every((x) => (!x.required || (answers[x.field] !== undefined && answers[x.field] !== '')) && (!x.every || !!rows?.rows));
  /** Sets an answer; a new value takes back the choices whose list depends on it. */
  const put = (f: string, v: unknown, l?: string) => {
    const gone = answers[f] === v ? [] : dependentsOf(asked, f);
    setAnswers((cur) => ({ ...without(cur, gone), [f]: v }));
    setPicked((cur) => ({ ...without(cur, gone), ...(l !== undefined ? { [f]: l } : {}) }));
  };
  if (!b.entity || (!b.ids.length && !b.result)) return null;
  const t = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  // G-PCW-52: a danger action (and its confirmation) in the danger tone, frame and text, as on the web
  // the button that sends a danger action is filled in the danger tone with inverse text (`send`); G-PCW-51: an action
  // no picked row passes is disabled, and says why
  const btn = (key: string, label: string, onPress: () => void, danger?: boolean, send?: boolean, none?: boolean) => (
    <View key={key} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(1) }}>
      <Pressable role="button" disabled={!!b.busy || !!none} aria-disabled={none || undefined} onPress={onPress} style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: 14, justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: th.c(danger ? 'status.danger' : 'surface.border'), backgroundColor: th.c(danger && send ? 'status.danger' : 'surface.base'), opacity: none ? 0.45 : 1 }}>
        <Text style={danger ? { ...t, color: th.c(send ? 'text.inverse' : 'status.danger') } : t}>{label}</Text>
      </Pressable>
      {none ? <Text style={{ ...t, color: th.c('text.muted') }}>{ctx.s('bulk.none_concerned', 'None of the picked rows')}</Text> : null}
    </View>
  );
  const s = b.summary;
  return (
    <View role="region" aria-label={ctx.s('bulk.title', 'Selected rows')} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(2) }}>
      {b.ids.length ? <Text role="status" style={{ ...t, fontWeight: '600' }}>{countText(ctx, 'bulk.selected', b.ids.length, '{n} selected')}</Text> : null}
      {b.ids.length && !b.tooMany
        ? asking
          ? [
              asking.confirm ? <Text key="q" style={t}>{asking.confirm}</Text> : null,
              ...asked.map((x) => (
                <View key={x.field} style={{ gap: th.space(1) }}>
                  <Text style={t}>{x.label}</Text>
                  {x.picker && x.every && !rows?.rows ? (
                    // G-PCW-57: what fits every picked row, once they are read
                    <Text role={rows?.error ? 'alert' : 'status'} style={t}>{rows?.error ?? ctx.s('bulk.reading_rows', 'Reading the picked rows…')}</Text>
                  ) : x.picker ? (
                    <RefPicker m={x.m} f={{ field: x.field, picker: x.picker }} id={`ask-${x.field}`} ctx={ctx} value={answers[x.field]} label={x.label} shown={picked[x.field]} meta={b.meta} values={askedValues(b.fixed(asking), without(answers, [x.field]))} every={x.every ? rows?.rows : undefined} set={(v, l) => put(x.field, v ?? undefined, l)} />
                  ) : x.options.length ? (
                    <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
                      {x.options.map((o) => btn(`${x.field}:${o.value}`, (answers[x.field] === o.value ? '✓ ' : '') + o.label, () => put(x.field, o.value)))}
                    </View>
                  ) : x.type === 'bool' && asking.call ? (
                    // a call's yes/no (G-PCW-66): a box, its label already said above
                    <Check on={(answers[x.field] ?? x.start) === true} label={ctx.s('bulk.yes', 'Yes')} onPress={() => put(x.field, (answers[x.field] ?? x.start) !== true)} />
                  ) : (
                    // a day is typed as the native form types it (`YYYY-MM-DD`, G-PCW-66): no platform date picker yet
                    <TextInput aria-label={x.label} {...(x.type === 'date' ? { placeholder: 'YYYY-MM-DD', inputMode: 'numeric' as const } : {})} multiline={!!x.multiline} numberOfLines={x.multiline ? 3 : undefined} value={String(answers[x.field] ?? '')} onChangeText={(v) => put(x.field, v || undefined)} style={{ ...t, minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: 8 }} />
                  )}
                </View>
              )),
              ready ? btn('y', b.labelOf(asking), () => (b.run(asking, answers), close()), !!asking.danger, true) : null,
              btn('n', ctx.s('bulk.back', 'Back'), close),
            ]
          : (node.props.actions ?? []).map((a: any) => btn(b.keyOf(a), b.labelOf(a), () => (a.confirm || a.ask ? setAsking(a) : b.run(a)), !!a.danger, false, b.concernedOf(a).run.length === 0))
        : null}
      {b.result?.error ? <Text role="alert" style={t}>{b.result.error}</Text> : null}
      {s && s.pending === 0 ? (
        <View role="status" style={{ flexBasis: '100%', gap: th.space(1) }}>
          <Text style={t}>{interpolate(ctx.s('bulk.summary', '{ok} succeeded, {refused} refused'), { ok: String(s.ok), refused: String(s.refused.length) })}</Text>
          {b.result?.left?.length ? <Text style={t}>{countText(ctx, 'bulk.left_out', b.result.left.length, '{n} not concerned, left out:')}</Text> : null}
          {(b.result?.left ?? []).map((r) => (
            <Text key={`left-${r.id}`} testID={`left-${r.id}`} style={t}>
              {r.name}
            </Text>
          ))}
          {s.refused.map((r) => (
            <Text key={r.id} style={{ ...t, color: th.c('status.danger') }}>
              {b.reason(r.code, r.params)}
            </Text>
          ))}
          {s.skipped.map((r) => (
            <Text key={`left-${r.id}`} style={t}>
              {b.leftOut(r.at)}
            </Text>
          ))}
        </View>
      ) : null}
    </View>
  );
}
