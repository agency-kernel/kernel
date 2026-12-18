// `page-header@1` on native: the title as a level-2 heading (the shell shows the page title at level 1), the subtitle muted, the actions below. Native icons
// draw nothing yet (native/src/registry.tsx `Icon`).
import { View } from 'react-native';
import type { DocAction } from '@s4/schema';
import { headerTitle } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { useRecords } from '../../../../native/src/blocks/kit.tsx';
import { ActionBtn, Icon, Txt, useT } from '../../../../native/src/registry.tsx';

export function NativePageHeader({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  // G40: the title's placeholders read the bound row (none bound: the title as written)
  const row = useRecords(p.title_from ?? {}, ctx).res.rows[0];
  return (
    <View testID={`node-${node.id}`} style={{ gap: th.space(2) }}>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(2) }}>
        <Icon name={p.icon} />
        <Txt role="heading" level={2} style={{ fontSize: th.title, fontWeight: '700' }}>
          {headerTitle(p, row)}
        </Txt>
      </View>
      {p.subtitle ? <Txt style={{ color: th.c('text.muted') }}>{p.subtitle}</Txt> : null}
      {node.actions.length > 0 && (
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
          {node.actions.map((a: DocAction, i: number) => (
            <ActionBtn key={i} a={a} ctx={ctx} />
          ))}
        </View>
      )}
    </View>
  );
}
