// `media@1` on native: the same cards (thumbnail or icon, title, description) or gallery (thumbnails with captions), in
// as many columns as the web's; an allowed link opens with the platform's opener (an anchor on the web build), anything
// else is plain text and loads no image.
import { useState } from 'react';
import { Image, Linking, Platform, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import type { Row } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { Icon, useT, webLink } from '../../../../native/src/registry.tsx';
import { cardsOf, columnsOf } from './logic.ts';

export function NativeMedia({ node, ctx }: NodeProps) {
  const th = useT();
  const p = node.props;
  const { res, loading } = useBinding(p, ctx);
  const [width, setWidth] = useState(0);
  if (!p.fields) return null;
  const cards = cardsOf(res.rows as Row[], p.fields, Array.isArray(p.hosts) ? p.hosts : []);
  const title: string = p.title ?? ctx.s('media.title', 'Media');
  const gallery = p.variant === 'gallery';
  const gap = th.space(3);
  const column = columnsOf(width, gallery ? 'gallery' : 'cards', gap).width;
  const text = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ ...text, fontSize: th.font * 1.1, fontWeight: '700' }}>
        {title}
      </Text>
      {!loading && !cards.length ? <Text style={{ ...text, color: th.c('text.muted') }}>{ctx.s('media.empty', 'Nothing to show yet.')}</Text> : null}
      <View role="list" onLayout={(e) => setWidth(e.nativeEvent.layout.width)} style={{ flexDirection: 'row', flexWrap: 'wrap', gap }}>
        {cards.map((c) => (
          <View role="listitem" key={c.id} style={{ width: column || '100%', flexDirection: gallery ? 'column' : 'row', gap: gallery ? th.space(1) : gap, alignItems: gallery ? 'stretch' : 'flex-start' }}>
            {c.thumb ? (
              <Image source={{ uri: c.thumb }} accessibilityIgnoresInvertColors style={{ width: gallery ? '100%' : 96, aspectRatio: 16 / 9, borderRadius: th.radius }} />
            ) : (
              <View testID="media-ph" style={{ width: gallery ? '100%' : 96, aspectRatio: 16 / 9, alignItems: 'center', justifyContent: 'center', backgroundColor: th.c('surface.raised'), borderRadius: th.radius }}>
                <Icon name={p.icon} size={parseFloat(th.t['font.size.display'])} color={th.c('text.muted')} />
              </View>
            )}
            <View style={{ flexShrink: 1, gap: th.space(1) }}>
              {c.href ? (
                <Text role="link" {...webLink(c.href, true)} onPress={() => Platform.OS !== 'web' && Linking.openURL(c.href!)} style={{ ...text, color: th.c('link'), fontWeight: '600' }}>
                  {c.title}
                </Text>
              ) : (
                <Text style={{ ...text, fontWeight: '600' }}>{c.title}</Text>
              )}
              {c.description && !gallery ? <Text style={{ ...text, fontSize: th.small, color: th.c('text.muted') }}>{c.description}</Text> : null}
            </View>
          </View>
        ))}
      </View>
    </View>
  );
}
