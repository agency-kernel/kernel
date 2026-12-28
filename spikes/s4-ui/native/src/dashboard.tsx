// k-dashboard-personal on native: the same personal grid as pressables. Customise opens it for arranging: each tile
// gets Move earlier and Move later, its sizes as one pressable each and, when it may be hidden, Hide; hidden tiles
// are listed under the grid with Show. Save keeps the layout with the person, Cancel drops it, Back to the standard
// removes it. The pressed control keeps the focus where its tile went. (Dragging is the web's, with a mouse; here the
// moves are pressed.) A narrow tile wraps its controls inside itself.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Pressable, View } from 'react-native';
import { TILE_SIZES, type TileSize } from '@s4/schema';
import { LAYOUT, tileSpan } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { Text } from './text.tsx';
import { useT } from './registry.tsx';
import { tileName, usePersonalGrid } from '../../web/src/dashboard-hook.ts';

const SIZE_TEXT: Record<TileSize, [string, string]> = {
  small: ['dashboard.size_small', 'Small'],
  medium: ['dashboard.size_medium', 'Medium'],
  large: ['dashboard.size_large', 'Large'],
};

export function NativePersonalGrid({ node, ctx }: NodeProps) {
  const th = useT();
  const g = usePersonalGrid(node, ctx);
  // ADR 036: no popup over an arrangement not saved yet, nor over a save on its way
  useHoldPopups(g.changed || g.saving);
  const s = ctx.s;
  const [w, setW] = useState(0);
  const gutter = LAYOUT.gap;
  const cellW = (span: number) => (w ? ((w - 11 * gutter) / 12) * span + (span - 1) * gutter : `${(span / 12) * 100}%`);
  const t = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  // the controls by name (`customise`, `<tile>:earlier`...), and the ones that cannot be pressed now
  const refs = useRef<Record<string, { focus?: () => void } | null>>({});
  const off = new Set<string>();
  // after a press: the first of the controls named that can be pressed takes the focus, so it is never lost
  const focusAfter = useRef<string[] | null>(null);
  const focusOn = (...keys: string[]) => (focusAfter.current = keys);
  useEffect(() => {
    const keys = focusAfter.current;
    if (!keys) return;
    const k = keys.find((k) => refs.current[k] && !off.has(k));
    if (!k) return;
    focusAfter.current = null;
    refs.current[k]?.focus?.();
  });
  const btn = (key: string, label: string, onPress: () => void, o: { disabled?: boolean; primary?: boolean; a11y?: string } = {}) => {
    if (o.disabled) off.add(key);
    return (
      <Pressable
        key={key}
        ref={(r: any) => void (refs.current[key] = r)}
        role="button"
        aria-label={o.a11y}
        disabled={o.disabled}
        aria-disabled={o.disabled || undefined}
        onPress={onPress}
        style={{
          minHeight: th.control,
          minWidth: 44,
          maxWidth: '100%',
          paddingHorizontal: th.space(3),
          justifyContent: 'center',
          borderRadius: th.radius,
          borderWidth: 1,
          borderColor: o.primary ? 'transparent' : th.c('surface.border'),
          backgroundColor: o.primary ? th.c('brand.primary') : th.c('surface.base'),
          opacity: o.disabled ? 0.45 : 1,
        }}
      >
        <Text style={{ ...t, color: o.primary ? th.c('text.inverse') : t.color, flexShrink: 1 }}>{label}</Text>
      </Pressable>
    );
  };
  const visible = g.tiles.filter((x) => x.shown);
  const hidden = g.tiles.filter((x) => !x.shown);
  /** A tile's own controls, the moves first: where the focus goes when the one pressed cannot be pressed again. */
  const inTile = (id: string) => [`${id}:earlier`, `${id}:later`, `${id}:size:own`];
  const cells: ReactNode[] = visible.map((x, i) => {
    const c = g.byId.get(x.id)!;
    const name = tileName(c);
    return (
      <View key={x.id} nativeID={`tile-${x.id}`} style={{ width: cellW(tileSpan(x, c.span ?? 12, g.personal)) as any, minWidth: 0, gap: th.space(2) }}>
        {g.editing ? (
          <View role="group" aria-label={name} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1), borderWidth: 1, borderStyle: 'dashed', borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(1), minWidth: 0 }}>
            {btn(`${x.id}:earlier`, s('dashboard.earlier', 'Earlier'), () => (focusOn(`${x.id}:earlier`, ...inTile(x.id)), g.step(x.id, -1)), { disabled: i === 0 || g.saving })}
            {btn(`${x.id}:later`, s('dashboard.later', 'Later'), () => (focusOn(`${x.id}:later`, ...inTile(x.id)), g.step(x.id, 1)), { disabled: i === visible.length - 1 || g.saving })}
            <View role="radiogroup" aria-label={s('dashboard.size', 'Size')} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1), minWidth: 0, maxWidth: '100%', flexShrink: 1 }}>
              {([null, ...TILE_SIZES] as (TileSize | null)[]).map((z) => {
                const key = `${x.id}:size:${z ?? 'own'}`;
                if (g.saving) off.add(key);
                return (
                  <Pressable
                    key={key}
                    ref={(r: any) => void (refs.current[key] = r)}
                    role="radio"
                    aria-checked={x.size === z}
                    disabled={g.saving}
                    onPress={() => g.resize(x.id, z)}
                    style={{ minHeight: th.control, minWidth: 44, maxWidth: '100%', paddingHorizontal: th.space(2), justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: x.size === z ? th.c('brand.primary') : th.c('surface.border') }}
                  >
                    <Text style={{ ...t, flexShrink: 1 }}>{z ? s(...SIZE_TEXT[z]) : s('dashboard.size_own', 'As the page sets it')}</Text>
                  </Pressable>
                );
              })}
            </View>
            {g.hideable(x.id) ? btn(`${x.id}:hide`, s('dashboard.hide', 'Hide'), () => (focusOn(`show:${x.id}`, 'stop'), g.show(x.id, false)), { disabled: g.saving }) : null}
          </View>
        ) : null}
        {ctx.render(c)}
      </View>
    );
  });
  const firstControls = visible.flatMap((x) => inTile(x.id));
  return (
    <View style={{ gap: th.space(2), minWidth: 0 }}>
      {g.canKeep ? (
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'flex-end', alignItems: 'center', gap: th.space(2) }}>
          {g.editing
            ? [
                btn('save', s('dashboard.save', 'Save'), () => (focusOn('customise', 'stop'), g.save()), { disabled: !g.changed || g.saving, primary: true }),
                btn('stop', s('dashboard.stop', 'Stop'), () => (focusOn('customise'), g.abandon()), { disabled: g.saving }),
                btn('reset', s('dashboard.reset', 'Back to the standard'), () => (focusOn('customise', 'stop'), g.reset()), { disabled: g.saving }),
              ]
            : btn('customise', s('dashboard.customise', 'Customise'), () => (focusOn(...firstControls, ...hidden.map((x) => `show:${x.id}`), 'stop'), g.begin()))}
          {g.failed ? (
            <Text role="alert" style={{ ...t, color: th.c('status.danger') }}>
              {s('dashboard.not_kept', 'Your layout was not kept. Try again.')}
            </Text>
          ) : null}
        </View>
      ) : null}
      <View onLayout={(e) => setW(e.nativeEvent.layout.width)} style={{ flexDirection: 'row', flexWrap: 'wrap', columnGap: gutter, rowGap: gutter }}>
        {cells}
      </View>
      {g.editing && hidden.length ? (
        <View role="region" aria-label={s('dashboard.hidden', 'Hidden tiles')} style={{ gap: th.space(1) }}>
          <Text style={{ ...t, color: th.c('text.muted'), fontWeight: '600' }}>{s('dashboard.hidden', 'Hidden tiles')}</Text>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
            {hidden.map((x) => {
              const name = tileName(g.byId.get(x.id));
              return (
                <View key={x.id} nativeID={`hidden-${x.id}`} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: th.space(2), maxWidth: '100%' }}>
                  <Text style={t}>{name}</Text>
                  {btn(`show:${x.id}`, s('dashboard.show', 'Show'), () => (focusOn(...inTile(x.id)), g.show(x.id, true)), { a11y: s('dashboard.show_one', 'Show {name}').replace('{name}', name), disabled: g.saving })}
                </View>
              );
            })}
          </View>
        </View>
      ) : null}
      <Text role="status" aria-live="polite" style={{ position: 'absolute', width: 1, height: 1, overflow: 'hidden', opacity: 0 }}>
        {g.editing ? g.said : ''}
      </Text>
    </View>
  );
}
