// `media@1` on native: the same cards as rows (thumbnail, title, description); an allowed link opens with the
// platform's opener (an anchor on the web build), anything else is plain text and loads no image.
import { Image, Linking, Platform, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import type { Row } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { useT, webLink } from '../../../../native/src/registry.tsx';
import { cardsOf } from './logic.ts';

export function NativeMedia({ node, ctx }: NodeProps) {
  const th = useT();
  const p = node.props;
  const { res, loading } = useBinding(p, ctx);
  if (!p.fields) return null;
  const cards = cardsOf(res.rows as Row[], p.fields, Array.isArray(p.hosts) ? p.hosts : []);
  const title: string = p.title ?? ctx.s('media.title', 'Media');
  const text = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ ...text, fontSize: th.font * 1.1, fontWeight: '700' }}>
        {title}
      </Text>
      {!loading && !cards.length ? <Text style={{ ...text, color: th.c('text.muted') }}>{ctx.s('media.empty', 'Nothing to show yet.')}</Text> : null}
      <View role="list" style={{ gap: th.space(2) }}>
        {cards.map((c) => (
          <View role="listitem" key={c.id} style={{ flexDirection: 'row', gap: th.space(3), alignItems: 'flex-start' }}>
            {c.thumb ? <Image source={{ uri: c.thumb }} accessibilityIgnoresInvertColors style={{ width: 96, height: 54, borderRadius: th.radius }} /> : null}
            <View style={{ flexShrink: 1, gap: th.space(1) }}>
              {c.href ? (
                <Text role="link" {...webLink(c.href, true)} onPress={() => Platform.OS !== 'web' && Linking.openURL(c.href!)} style={{ ...text, color: th.c('link'), fontWeight: '600' }}>
                  {c.title}
                </Text>
              ) : (
                <Text style={{ ...text, fontWeight: '600' }}>{c.title}</Text>
              )}
              {c.description ? <Text style={{ ...text, fontSize: th.small, color: th.c('text.muted') }}>{c.description}</Text> : null}
            </View>
          </View>
        ))}
      </View>
    </View>
  );
}
