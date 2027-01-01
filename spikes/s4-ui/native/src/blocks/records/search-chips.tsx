// RULE-LST-004 on a phone: the list's search box; with `chips`, the keyboard's search key keeps what is typed as a chip.
import { View } from 'react-native';
import { addChip, chipsOf, dropChip, typedOf, typeOver } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { TextInput } from '../../text.tsx';
import { Btn, useT } from '../kit.tsx';

export function ListSearch({ search, q, setQ, ctx }: { search: { label?: string; chips?: boolean }; q: string; setQ: (q: string) => void; ctx: RenderCtx }) {
  const th = useT();
  const label = search.label ?? ctx.s('table.search', 'Search');
  const chips = search.chips ? chipsOf(q) : [];
  return (
    <View style={{ gap: th.space(1) }}>
      <TextInput
        role="searchbox"
        aria-label={label}
        placeholder={label}
        value={search.chips ? typedOf(q) : q}
        onChangeText={(v) => setQ(search.chips ? typeOver(q, v) : v)}
        {...(search.chips ? { returnKeyType: 'search', submitBehavior: 'submit', onSubmitEditing: () => setQ(addChip(q)) } : {})}
        style={{ minHeight: th.control, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), fontSize: th.font, color: th.c('text.default') }}
      />
      {chips.length ? (
        <View role="group" aria-label={ctx.s('table.search_chips', 'Searches')} style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
          {chips.map((c, i) => (
            <Btn key={c} label={`${c} ×`} name={`${ctx.s('table.search_drop', 'Remove search')}: ${c}`} onPress={() => setQ(dropChip(q, i))} />
          ))}
        </View>
      ) : null}
    </View>
  );
}
