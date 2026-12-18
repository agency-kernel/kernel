// How a drawer region opens on each platform (G44). On a phone or tablet it is a sheet: a system modal that slides up
// over the whole screen (a page sheet on iOS), which the Android back button and the iOS swipe-down close through the
// drawer's `close` route. An absolutely placed view only covers the scroll content it sits in, not the screen, and
// the back button would leave the page instead of the drawer. In a browser (the native-web export and its harness)
// it stays the fixed overlay the web renderer draws.
import type { ComponentType } from 'react';
import { Modal, type ModalProps } from 'react-native';

export type DrawerFrame =
  | { kind: 'sheet'; animationType: 'slide'; presentationStyle: 'pageSheet' }
  | { kind: 'overlay' };

export function drawerFrame(os: string): DrawerFrame {
  return os === 'ios' || os === 'android' ? { kind: 'sheet', animationType: 'slide', presentationStyle: 'pageSheet' } : { kind: 'overlay' };
}

/** The system modal a sheet opens in, read at render: React Native's own (a test draws it inline to see its props). */
export const SHEET: { Modal: ComponentType<ModalProps> } = { Modal };
