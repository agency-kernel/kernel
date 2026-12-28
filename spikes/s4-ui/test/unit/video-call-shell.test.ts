// The call shell (k-call-shell): one call per tab, kept across page changes, ended only by leaving or another call.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createCallShell, dockMode, type CallStart } from '../../web/src/blocks/video-call/shell.ts';

const call = (key: string, token = 't'): CallStart => ({
  room: { url: 'wss://lk.example.test', token, screenShare: false, watcher: false, shown: false, attempts: 0, controls: [], backgrounds: [], hands: { hands: [], version: 0 }, rating: false, assistant: false },
  renew: async () => null,
  key,
  home: `#/page.call?id=${key}`,
  s: (_k, f) => f ?? '',
});

test('a call is kept until the person leaves; the same join again keeps it; another call replaces it', () => {
  const shell = createCallShell();
  let told = 0;
  shell.subscribe(() => told++);
  assert.equal(shell.current(), null);
  shell.start(call('o1'));
  const a = shell.current()!;
  assert.equal(a.key, 'o1');
  // the call page opened again asks the join route again, which mints a new token: still the same call
  shell.start(call('o1', 't2'));
  assert.equal(shell.current(), a, 'CALL REJOINED WHEN ITS PAGE WAS OPENED AGAIN');
  // the call page goes and comes back: the call stays
  const place = {} as HTMLElement;
  shell.setSlot(place);
  shell.setSlot(null);
  assert.equal(shell.current(), a, 'CALL ENDED WITH ITS PAGE');
  shell.start(call('o2'));
  const b = shell.current()!;
  assert.equal(b.key, 'o2', 'another call replaces it');
  assert.notEqual(b.id, a.id, 'each call its own id');
  shell.end();
  assert.equal(shell.current(), null);
  shell.end();
  assert.equal(told, 5, 'each change told once, a no-op told nothing');
  // after leaving, the same join starts a new call
  shell.start(call('o1', 't3'));
  assert.notEqual(shell.current()!.id, a.id, 'joining again after leaving is a new call');
});

test('the dock is full over the call page, small elsewhere, absent without a call', () => {
  assert.equal(dockMode(null, null), 'none');
  assert.equal(dockMode(null, {} as HTMLElement), 'none');
  assert.equal(dockMode({ ...call('o1'), id: 1 }, {} as HTMLElement), 'full');
  assert.equal(dockMode({ ...call('o1'), id: 1 }, null), 'mini');
});
