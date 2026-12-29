// Popups on native (ADR 036): a system modal over the whole app, its navigation included, and banners above the page.
// A blocking one ignores the back button (Escape in a browser); signing out always stays possible.
import { ScrollView, View } from 'react-native';
import { Text } from '../../../../native/src/text.tsx';
import { usePopups, type RenderCtx } from '@s4/runtime/host';
import type { Popup, PopupAction, PopupState } from '@s4/runtime';
import { Btn, H, Txt, useT } from '../../../../native/src/registry.tsx';
import { color } from '../../../../native/src/theme/portable.ts';
import { dialogShape } from '../../../../native/src/button-shape.ts';
import { SHEET } from '../../../../native/src/drawer-sheet.ts';
import { popupButtons, popupError } from './logic.ts';

type Act = (p: Popup, what: PopupAction | 'snooze') => void;
type Props = { p: Popup; error: PopupState['error']; strings: Record<string, string>; act: Act };

const Buttons = ({ p, strings, act }: Omit<Props, 'error'>) => popupButtons(p, strings).map((b) => <Btn key={b.key} label={b.label} primary={b.primary} onPress={() => act(p, b.what)} />);

export function PopupView({ p, error, strings, act, signOut }: Props & { signOut?: () => void }) {
  const th = useT();
  const shape = dialogShape(th.t);
  const wrong = popupError(p, error, strings);
  const place = p.as === 'sheet' ? 'flex-end' : 'center';
  const full = p.as === 'screen';
  const scrim = th.c('overlay.scrim');
  const body = (
    <View style={{ flex: 1, justifyContent: place, padding: p.as === 'dialog' ? 16 : 0, backgroundColor: scrim && color(scrim, { strict: false }) }}>
      <View
        role="dialog"
        aria-modal
        aria-label={p.title}
        testID={`popup-${p.id}`}
        style={{ backgroundColor: th.c('surface.base'), maxHeight: '100%', ...(full ? { flex: 1, justifyContent: 'center' } : { borderRadius: shape.borderRadius }), ...(p.as === 'dialog' ? { width: '100%', maxWidth: 448, alignSelf: 'center' } : {}) }}
      >
        <ScrollView style={{ flexGrow: 0 }} contentContainerStyle={{ padding: shape.padding, gap: 12 }}>
          <H level={2}>{p.title}</H>
          {p.text ? <Txt>{p.text}</Txt> : null}
          {wrong ? (
            <Text role="alert" style={{ color: th.c('status.danger') }}>
              {wrong}
            </Text>
          ) : null}
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 8 }}>
            {p.blocking && signOut ? <Btn label={strings['shell.sign_out'] ?? 'shell.sign_out'} onPress={signOut} /> : null}
            <Buttons p={p} strings={strings} act={act} />
          </View>
        </ScrollView>
      </View>
    </View>
  );
  // the back button: closes one that may be closed, nothing on a blocking one
  const back = () => void (!p.blocking && act(p, { close: true }));
  return (
    <SHEET.Modal visible transparent animationType="fade" onRequestClose={back}>
      {body}
    </SHEET.Modal>
  );
}

export function PopupBanners({ banners, error, strings, act }: { banners: Popup[]; error: PopupState['error']; strings: Record<string, string>; act: Act }) {
  const th = useT();
  return (
    <View aria-live="polite" testID="popup-banners">
      {banners.map((b) => (
        <View key={b.id} testID={`popup-banner-${b.id}`} style={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: 8, padding: 12, marginBottom: 8, borderWidth: 1, borderRadius: 12, borderColor: th.c('status.info'), backgroundColor: th.c('status.infoSoft') }}>
          <View style={{ flexGrow: 1, flexShrink: 1, flexBasis: 200 }}>
            <Txt style={{ fontWeight: '700', color: th.c('status.onInfo') }}>{b.title}</Txt>
            {b.text ? <Txt style={{ color: th.c('status.onInfo') }}>{b.text}</Txt> : null}
            {popupError(b, error, strings) ? <Text role="alert">{popupError(b, error, strings)}</Text> : null}
          </View>
          <Buttons p={b} strings={strings} act={act} />
        </View>
      ))}
    </View>
  );
}

/** The app's popups: the banners where it sits, the dialog over everything. */
export function NativePopups({ ctx, signOut }: { ctx: RenderCtx; signOut?: () => void }) {
  const { popup, banners, error, act } = usePopups(ctx, 'mobile');
  const strings = ctx.doc.strings;
  if (!ctx.doc.nav.popups) return null;
  return (
    <>
      <PopupBanners banners={banners} error={error} strings={strings} act={act} />
      {popup ? <PopupView key={`${popup.id}:${popup.revision}`} p={popup} error={error} strings={strings} act={act} signOut={signOut} /> : null}
    </>
  );
}
