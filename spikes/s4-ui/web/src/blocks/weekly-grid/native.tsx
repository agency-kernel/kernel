// `weekly-grid@1` on native: a phone-first form of the same data, one row per day listing its windows (each a
// button that removes it when the remove command is configured), and an add row (day, start, end as HH:MM) when the
// create command is. Same logic and writes as the web grid.
import { useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../../../native/src/text.tsx';
import { interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { hhmm, minutesOf, overlaps } from './logic.ts';
import { useGrid } from './hooks.ts';

function Chip({ label, on, onPress, accessibilityLabel }: { label: string; on?: boolean; onPress?: () => void; accessibilityLabel?: string }) {
  const th = useT();
  return (
    <Pressable
      role="button"
      aria-label={accessibilityLabel}
      aria-pressed={onPress ? !!on : undefined}
      disabled={!onPress}
      onPress={onPress}
      style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: th.space(3), justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: on ? 'transparent' : th.c('surface.border'), backgroundColor: on ? th.c('brand.primary') : th.c('surface.base') }}
    >
      <Text style={{ color: on ? th.c('brand.onPrimary') : th.c('text.default'), fontSize: th.font, fontFamily: th.family }}>{label}</Text>
    </Pressable>
  );
}

export function NativeWeeklyGrid({ node, ctx }: NodeProps) {
  const th = useT();
  const g = useGrid(node, ctx);
  const [day, setDay] = useState('');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [error, setError] = useState('');
  useHoldPopups(!!(from || to)); // ADR 036: no popup over unsaved input
  const title: string = node.props.title ?? ctx.s('weekly.title', 'Weekly times');
  if (g.unbound.length)
    return (
      <View role="region" aria-label={title} style={{ gap: th.space(2) }}>
        <Text role="heading" style={{ color: th.c('text.default'), fontSize: th.font, fontFamily: th.family, fontWeight: '600' }}>{title}</Text>
        <Text style={{ color: th.c('text.default'), fontSize: th.font, fontFamily: th.family }}>{interpolate(node.props.unbound ?? ctx.s('weekly.unbound', 'Set {field} first: the times are kept per {field}.'), { field: g.unbound.join(', ') })}</Text>
      </View>
    );
  if (!g.ok || !g.days.length) return null;
  const start = minutesOf(from);
  const end = minutesOf(to);
  const valid = !!day && start !== null && end !== null && start < end && !overlaps(g.byDay[day] ?? [], start, end);
  const input = { minHeight: th.control, minWidth: 88, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), color: th.c('text.default'), fontSize: th.font };
  const done = (e: string | null) => {
    setError(e ?? '');
    if (!e) (setFrom(''), setTo(''));
  };
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ color: th.c('text.default'), fontSize: th.font * 1.1, fontWeight: '700', fontFamily: th.family }}>
        {title}
      </Text>
      {g.days.map((d) => (
        <View key={d.value} role="group" aria-label={d.label} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(2) }}>
          <Text style={{ minWidth: 88, color: th.c('text.muted'), fontSize: th.small, fontFamily: th.family }}>{d.label}</Text>
          {(g.byDay[d.value] ?? []).map((w) => {
            const range = `${hhmm(w.start)}–${hhmm(w.end)}`;
            return <Chip key={w.id} label={range} accessibilityLabel={g.canRemoveWindow(w) ? `${ctx.s('weekly.remove', 'Remove')} ${d.label} ${range}` : `${d.label} ${range}`} onPress={g.canRemoveWindow(w) ? () => g.remove(w).then(done) : undefined} />;
          })}
        </View>
      ))}
      {g.canAdd && (
        <View role="group" aria-label={ctx.s('weekly.add', 'Add')} style={{ gap: th.space(2) }}>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
            {g.days.map((d) => (
              <Chip key={d.value} label={d.label} on={day === d.value} onPress={() => setDay(d.value)} />
            ))}
          </View>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
            <TextInput aria-label={ctx.s('filter.from', 'From')} placeholder="HH:MM" value={from} onChangeText={setFrom} style={input} />
            <TextInput aria-label={ctx.s('filter.to', 'To')} placeholder="HH:MM" value={to} onChangeText={setTo} style={input} />
            <Chip label={ctx.s('weekly.add', 'Add')} onPress={valid ? () => g.add(day, start!, end!).then(done) : undefined} />
          </View>
        </View>
      )}
      {error ? <Text role="alert">{error}</Text> : null}
    </View>
  );
}
