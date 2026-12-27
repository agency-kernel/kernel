// `chooser@1` on native: the same options as pressable rows (a route or a call's form as a link, a command as a
// button), icon in its tone. Same logic as the web renderer.
import { Platform, Pressable, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import { evalArgs, toneOf, toneValue } from '@s4/runtime';
import { toHash, type NodeProps } from '@s4/runtime/host';
import { Icon, useT, webLink } from '../../../../native/src/registry.tsx';
import { actionOf, shownOptions } from './logic.ts';

export function NativeChooser({ node, ctx }: NodeProps) {
  const th = useT();
  const p = node.props;
  const options = shownOptions(p.options);
  if (!options.length) return null;
  const title: string = p.title ?? ctx.s('chooser.title', 'Create');
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ color: th.c('text.default'), fontSize: th.font * 1.1, fontWeight: '700', fontFamily: th.family }}>
        {title}
      </Text>
      {p.intro ? <Text style={{ color: th.c('text.muted'), fontSize: th.font, fontFamily: th.family }}>{p.intro}</Text> : null}
      <View role="list" style={{ gap: th.space(2) }}>
        {options.map((o) => {
          const a = actionOf(o);
          const link = a.kind === 'route';
          const href = link ? toHash(a.route, evalArgs(a.args, ctx.scope)) : '';
          return (
            <View role="listitem" key={o.id}>
              <Pressable
                role={link ? 'link' : 'button'}
                testID={`option-${o.id}`}
                {...(link ? webLink(href, false) : {})}
                onPress={() => {
                  if (link && Platform.OS === 'web') return; // the anchor navigates (hash)
                  ctx.run(a);
                }}
                style={{ flexDirection: 'row', gap: th.space(3), minHeight: th.control, padding: th.space(3), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.base') }}
              >
                {o.icon ? (
                  <View style={{ paddingTop: th.space(1) }}>
                    <Text style={{ color: toneValue(toneOf(o.tone), th.t) }}>
                      <Icon name={o.icon} />
                    </Text>
                  </View>
                ) : null}
                <View style={{ flexShrink: 1, gap: th.space(1) }}>
                  <Text style={{ color: th.c('text.default'), fontSize: th.font, fontWeight: '600', fontFamily: th.family }}>{o.label}</Text>
                  {o.description ? <Text style={{ color: th.c('text.muted'), fontSize: th.small, fontFamily: th.family }}>{o.description}</Text> : null}
                </View>
              </Pressable>
            </View>
          );
        })}
      </View>
    </View>
  );
}
