// G-UX-1, G37: the shell's words before a document arrives are the core strings state.loading/error/retry.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SHELL_TEXT, shellText } from '@s4/runtime';
import { core } from './helpers.ts';

test('G-UX-1 the shell text of each locale equals the core strings', () => {
  for (const [loc, t] of Object.entries(SHELL_TEXT)) {
    const s = (core.i18n as any)[loc];
    assert.ok(s, `core strings for ${loc}`);
    assert.deepEqual(
      t,
      { loading: s['state.loading'], error: s['state.error'], retry: s['state.retry'], signedOut: s['state.signed_out'], signInAgain: s['state.sign_in_again'], noApp: s['state.no_app'], byLink: s['state.sign_in_by_link'], accessClosed: s['state.access_closed'], signOut: s['shell.sign_out'], updateSoon: s['state.update_soon'], updateNeeded: s['state.update_needed'], updateNow: s['state.update_now'] },
      `G-UX-1: SHELL TEXT IS THE CORE STRINGS, ${loc}`,
    );
  }
  assert.deepEqual(Object.keys(SHELL_TEXT).sort(), Object.keys(core.i18n).sort(), 'every core locale has shell text');
  assert.equal(shellText('fr-CA').loading, 'Chargement');
  assert.equal(shellText('xx').loading, 'Loading');
});
