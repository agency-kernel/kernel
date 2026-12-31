// `media-card@1` on native: the same cards in one column. An image shows with its caption as accessibility label; a
// video shows a play button that opens its address (no inline player in the harness); a refused address shows none.
// Pack assets (`asset:`) are not loaded on native: a device has no base to resolve them against, so they show the note.
import { useEffect, useState } from 'react';
import { Image, Linking, Pressable, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { useCards, usePicture, type PictureAt } from './hooks.ts';

/** An uploaded picture, read as the person signed in and shown from memory. */
function Uploaded({ ctx, at, caption }: { ctx: RenderCtx; at: PictureAt; caption: string }) {
  const th = useT();
  const blob = usePicture(ctx, at);
  const [uri, setUri] = useState<string | null>(null);
  const [bad, setBad] = useState(false);
  useEffect(() => {
    if (!blob) return;
    let live = true;
    const r = new FileReader();
    r.onload = () => live && setUri(String(r.result));
    r.onerror = () => live && setBad(true);
    r.readAsDataURL(blob);
    return () => void (live = false);
  }, [blob]);
  if (blob === false || bad)
    return <Text style={{ color: th.c('text.muted'), fontFamily: th.family, fontSize: th.small, padding: th.space(3) }}>{ctx.s('media.unreadable', 'This picture could not be loaded.')}</Text>;
  return uri ? <Image source={{ uri }} onError={() => setBad(true)} accessibilityLabel={caption} style={{ width: '100%', aspectRatio: 16 / 9 }} /> : <View style={{ aspectRatio: 16 / 9 }} />;
}

export function NativeMediaCards({ node, ctx }: NodeProps) {
  const th = useT();
  const m = useCards(node, ctx, { assets: false });
  if (!m.ok) return null;
  const title: string = node.props.title ?? ctx.s('media.title', 'Media');
  const text = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ ...text, fontSize: th.font * 1.1, fontWeight: '700' }}>
        {title}
      </Text>
      <View role="list" style={{ gap: th.space(2) }}>
        {m.cards.map((c) => (
          <View role="listitem" key={c.id} style={{ borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, overflow: 'hidden', backgroundColor: th.c('surface.base') }}>
            {c.at ? (
              <Uploaded key={c.at.digest} ctx={ctx} at={c.at} caption={c.caption} />
            ) : c.empty ? (
              <Text style={{ ...text, color: th.c('text.muted'), fontSize: th.small, padding: th.space(3) }}>{ctx.s('media.none', 'No picture yet.')}</Text>
            ) : !c.src ? (
              <Text style={{ ...text, color: th.c('text.muted'), fontSize: th.small, padding: th.space(3) }}>{ctx.s('media.blocked', 'Not shown: this address is not allowed here.')}</Text>
            ) : c.video ? (
              <Pressable role="button" aria-label={`${ctx.s('media.play', 'Play')} ${c.caption}`} onPress={() => Linking.openURL(c.src!)} style={{ minHeight: th.control * 2, alignItems: 'center', justifyContent: 'center' }}>
                <Text aria-hidden style={{ ...text, fontSize: th.font * 2 }}>
                  ▶
                </Text>
              </Pressable>
            ) : (
              <Image source={{ uri: c.src }} accessibilityLabel={c.caption} style={{ width: '100%', aspectRatio: 16 / 9 }} />
            )}
            <View style={{ flexDirection: 'row', justifyContent: 'space-between', gap: th.space(2), padding: th.space(2) }}>
              <Text style={{ ...text, flex: 1 }}>{c.caption}</Text>
              {c.status ? <Text style={{ ...text, color: th.c('text.muted'), fontSize: th.small }}>{m.statusLabel(c.status)}</Text> : null}
            </View>
          </View>
        ))}
      </View>
    </View>
  );
}
