// RULE-MOBUI-070 on a phone: the line above the page while there is no network. The app asks the server again by itself
// (`GET /v1/languages`, a small read anyone may make) until it answers. As on web, the place it is said in is always on
// the page: a screen reader tells what changes in it.
import { useCallback } from 'react';
import { View } from 'react-native';
import { LAYOUT, type RecordsApi } from '@s4/runtime';
import { useOffline, type RenderCtx } from '@s4/runtime/host';
import { Text } from '../text.tsx';

export function NativeOffline({ ctx, text }: { ctx: RenderCtx; text: string }) {
  const api = ctx.api as RecordsApi;
  const ask = useCallback(() => (api.kind === 'records' ? api.languages() : undefined), [api]);
  const off = useOffline(ask);
  return (
    <View role="status" accessibilityLiveRegion="polite" testID="offline">
      {off && (
        <Text style={{ marginBottom: LAYOUT.gap, padding: LAYOUT.gap, borderWidth: 1, borderColor: ctx.theme['color.surface.border'], color: ctx.theme['color.text.default'] }}>{text}</Text>
      )}
    </View>
  );
}
