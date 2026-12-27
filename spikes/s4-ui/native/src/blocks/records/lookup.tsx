// The native text field with suggestions from an outside lookup (ADR 035 decision 9; web: blocks/picker/lookup.tsx).
import { useEffect, useRef, useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text } from '../../text.tsx';
import { interpolate, type FieldMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { useSuggestions } from '../../../../web/src/blocks/picker/hooks.ts';
import { sourceOf, suggested } from '../../../../web/src/blocks/picker/logic.ts';
import { useT } from '../kit.tsx';
import { Box } from './inputs.tsx';

/** Leaving the field closes the list, but the press on a suggestion leaves it first. */
const LEAVE_MS = 250;

export function LookupInput({ m, n, value, set, id, label, err, ctx }: { m: FieldMeta; n: string; value: unknown; set: (v: string, filled?: Record<string, unknown>) => void; id: string; label: string; err?: string; ctx: RenderCtx }) {
  const th = useT();
  const [asking, setAsking] = useState(false);
  const leaving = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(leaving.current), []);
  const source = sourceOf(m)!;
  const text = typeof value === 'string' ? value : '';
  const items = useSuggestions(ctx, source.connector, text, asking);
  return (
    <View style={{ gap: th.space(1) }}>
      <Box
        th={th}
        err={err}
        nativeID={id}
        role="combobox"
        aria-label={label}
        aria-expanded={items.length > 0}
        aria-invalid={err ? true : undefined}
        aria-required={m.required || undefined}
        value={text}
        onBlur={() => (leaving.current = setTimeout(() => setAsking(false), LEAVE_MS))}
        onChangeText={(t: string) => (setAsking(true), set(t))}
      />
      {items.length > 0 ? (
        <View role={'listbox' as any} aria-label={interpolate(ctx.s('picker.suggestions', 'Suggestions: {label}'), { label: m.label })}>
          {items.map((x) => (
            <Pressable
              key={x.label}
              role="option"
              aria-selected={false}
              onPressIn={() => clearTimeout(leaving.current)}
              onPress={() => {
                const to = suggested(source, n, x);
                setAsking(false);
                set(to.text, to.rest);
              }}
              style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: th.space(2) }}
            >
              <Text style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>{x.label}</Text>
            </Pressable>
          ))}
        </View>
      ) : null}
    </View>
  );
}
