// The segmented widget on native: a radio group of pressables in one wrapping row; same logic as the web widget.
import { Pressable, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import { choiceShape } from '../../../../native/src/button-shape.ts';
import { StateFill, useT } from '../../../../native/src/registry.tsx';
import { choose, type SegOption } from './logic.ts';

export function NativeSegmented({ label, described, options, value, nullable, disabled, onChange }: { label: string; described?: object; options: SegOption[]; value: unknown; nullable?: boolean; disabled?: boolean; onChange: (v: string | null) => void }) {
  const th = useT();
  return (
    <View role="radiogroup" aria-label={label} {...described} testID="segmented" style={{ flexDirection: 'row', flexWrap: 'wrap', ...choiceShape(th.t, false).track, overflow: 'hidden', alignSelf: 'flex-start' }}>
      {options.map((o) => {
        const on = o.value === value;
        return (
          <Pressable
            key={o.value}
            role="radio"
            aria-checked={on}
            aria-disabled={disabled || undefined}
            disabled={disabled}
            onPress={() => !disabled && onChange(choose(value, o.value, !!nullable))}
            style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: th.space(3), justifyContent: 'center', ...choiceShape(th.t, on).box, opacity: disabled ? 0.45 : 1 }}
          >
            {(at) => (
              <>
                <StateFill at={at} disabled={disabled || on} radius={choiceShape(th.t, on).box.borderRadius} />
                <Text style={{ ...choiceShape(th.t, on).label, fontSize: th.font, fontFamily: th.family, fontWeight: on ? '600' : '400' }}>{o.label}</Text>
              </>
            )}
          </Pressable>
        );
      })}
    </View>
  );
}
