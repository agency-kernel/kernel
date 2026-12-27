// The row's overflow on native (block B2): a "More actions" toggle that shows the remaining actions below it.
import { useState, type ReactNode } from 'react';
import { Pressable, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import { useT } from '../../../../native/src/registry.tsx';

export function NativeRowActionsMenu({ label, items }: { label: string; items: ReactNode[] }) {
  const th = useT();
  const [open, setOpen] = useState(false);
  if (!items.length) return null;
  return (
    <View style={{ gap: th.space(1) }}>
      <Pressable role="button" aria-expanded={open} onPress={() => setOpen(!open)} style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: 14, justifyContent: 'center', borderRadius: th.radius, borderWidth: 1, borderColor: th.c('surface.border'), backgroundColor: th.c('surface.base') }}>
        <Text style={{ color: th.c('text.default'), fontSize: th.font, fontFamily: th.family }}>{label}</Text>
      </Pressable>
      {open ? (
        <View role="menu" aria-label={label} style={{ gap: th.space(1) }}>
          {items}
        </View>
      ) : null}
    </View>
  );
}
