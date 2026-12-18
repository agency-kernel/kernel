// G44: a drawer region opens as a sheet on a device: a system modal over the whole screen whose back button and
// swipe-down go to the drawer's `close` route. In a browser (the native-web export) it stays the fixed overlay the web
// renderer draws (test/e2e/native-drawer.spec.ts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { html, recordsCtx } from './native-render.ts';


const { drawerFrame, SHEET } = await import('../../native/src/drawer-sheet.ts');
const { Platform } = await import('react-native');
const { nativeRegistry } = await import('../../native/src/registry.tsx');

test('a device opens a drawer as a sheet, a browser as an overlay', () => {
  for (const os of ['ios', 'android']) assert.deepEqual(drawerFrame(os), { kind: 'sheet', animationType: 'slide', presentationStyle: 'pageSheet' }, os);
  for (const os of ['web', 'windows', 'macos']) assert.equal(drawerFrame(os).kind, 'overlay', os);
});

/** A drawer region drawn on `os`, with react-native's Modal recorded: its props, and its children drawn inline. */
function drawerOn(os: string, nav: { route: string; args: Record<string, string> }[]) {
  const was = { os: Platform.OS, modal: SHEET.Modal };
  const modals: any[] = [];
  (Platform as any).OS = os;
  SHEET.Modal = ((p: any) => (modals.push(p), h('div', { 'data-modal': p.presentationStyle }, p.children))) as any;
  try {
    const Region = nativeRegistry([]).primitives.region as any;
    const node = { type: 'region', id: 'd', label: 'Write the report', drawer: { open_on: 'write', close: { kind: 'route', route: 'page.report', args: { id: 'params.id' } } }, children: [] };
    const ctx = recordsCtx({ scope: { params: { id: 's1', write: 's1' } }, navigate: (route: string, args: Record<string, string>) => nav.push({ route, args }) });
    return { markup: html(h(Region, { node, ctx })), modals };
  } finally {
    (Platform as any).OS = was.os;
    SHEET.Modal = was.modal;
  }
}

test('on a device the open drawer is a modal sheet; back closes it through its close route', () => {
  const nav: { route: string; args: Record<string, string> }[] = [];
  const { markup, modals } = drawerOn('android', nav);
  assert.equal(modals.length, 1, 'a system modal, not a view placed inside the scroll content');
  assert.equal(modals[0].presentationStyle, 'pageSheet');
  assert.equal(modals[0].visible, true);
  assert.match(markup, /role="dialog"[^>]*aria-label="Write the report"|aria-label="Write the report"[^>]*role="dialog"/, 'the sheet is the named dialog');
  modals[0].onRequestClose();
  assert.deepEqual(nav, [{ route: 'page.report', args: { id: 's1' } }], 'the back button goes to the close route');
  const web = drawerOn('web', []);
  assert.equal(web.modals.length, 0, 'a browser keeps the overlay');
  assert.match(web.markup, /role="dialog"/);
});
