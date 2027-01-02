// k-push-register (runtime `push-device`): whose device the app registers, and what is left when they sign out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { forgetDevice, giveBackLeft, registerDevice, type PushSource } from '../../runtime/src/push-device.ts';

const tick = () => new Promise((r) => setTimeout(r, 0));

function phone(kept: Record<string, string> = {}, answers: (string | null)[] = []) {
  const said: string[] = [];
  let n = 0;
  let follow: (t: string) => void = () => {};
  const source: PushSource = {
    platform: 'android',
    token: async () => `token-${n}`,
    forget: async () => void (n++, said.push('token given back')),
    changed: (f) => ((follow = f), () => (follow = () => {})),
  };
  const store = { getItem: (k: string) => kept[k] ?? null, setItem: (k: string, v: string) => void (kept[k] = v), removeItem: (k: string) => void delete kept[k] };
  const api = {
    putDevice: async (d: string, t: string, p: string) => (said.push(`put ${d} ${t} ${p}`), answers.shift() ?? null),
    dropDevice: async (d: string) => (said.push(`drop ${d}`), null),
  };
  let ids = 0;
  return { said, kept, source, store, api, id: () => `id-${++ids}`, change: (t: string) => follow(t) };
}

test('the device is registered at every start under one id, and again when its token changes', async () => {
  const p = phone();
  await registerDevice(p.api, p.source, 'agency/one', p.store, p.id).sent;
  const again = registerDevice(p.api, p.source, 'agency/one', p.store, p.id);
  await again.sent;
  p.change('token-new');
  await tick();
  assert.deepEqual(p.said, ['put id-1 token-0 android', 'put id-1 token-0 android', 'put id-1 token-new android']);
  again.stop();
  p.change('token-late');
  await tick();
  assert.equal(p.said.length, 3, 'A STOPPED FOLLOWER STILL SENDS');
  await forgetDevice();
});

test('a person who did not allow notifications registers nothing', async () => {
  const p = phone();
  await registerDevice(p.api, { ...p.source, token: async () => null }, 'agency/one', p.store, p.id).sent;
  assert.deepEqual(p.said, []);
  await forgetDevice();
});

test('signing out removes the device and gives the token back', async () => {
  const p = phone();
  await registerDevice(p.api, p.source, 'agency/one', p.store, p.id).sent;
  p.said.length = 0;
  await forgetDevice();
  assert.equal(p.said[0], 'drop id-1', 'THE DEVICE STAYS AFTER SIGN-OUT');
  assert.ok(p.said.includes('token given back'), 'THE TOKEN STAYS AFTER SIGN-OUT');
  assert.equal(p.kept['s4.push.owner'], undefined);
  p.change('token-late');
  await tick();
  assert.ok(!p.said.some((x) => x.startsWith('put')), 'A DEVICE IS REGISTERED AFTER SIGN-OUT');
});

test('signing out while the registration is on its way: the removal is the last word', async () => {
  const p = phone();
  let land = () => {};
  const put = p.api.putDevice;
  const api = { ...p.api, putDevice: async (d: string, t: string, pl: string) => (await new Promise<void>((r) => (land = r)), put(d, t, pl)) };
  registerDevice(api, p.source, 'agency/one', p.store, p.id);
  await tick();
  const left = forgetDevice();
  land();
  await left;
  assert.equal(p.said.at(-1), 'drop id-1', 'A LATE REGISTRATION OUTLIVES THE SIGN-OUT');
});

test('a device last registered for someone else gives its token back before it is registered again', async () => {
  const p = phone({ 's4.push.device': 'id-9', 's4.push.owner': 'agency/one' });
  await registerDevice(p.api, p.source, 'other/two', p.store, p.id).sent;
  assert.deepEqual(p.said, ['token given back', 'put id-9 token-1 android'], 'THE OLD TOKEN SERVES TWO PEOPLE');
  assert.equal(p.kept['s4.push.owner'], 'other/two');
  await forgetDevice();
});

test('an id the server holds for something else is changed once; any other refusal is left alone', async () => {
  const p = phone({}, ['push.device_taken', null]);
  await registerDevice(p.api, p.source, 'agency/one', p.store, p.id).sent;
  assert.deepEqual(p.said, ['put id-1 token-0 android', 'put id-2 token-0 android']);
  assert.equal(p.kept['s4.push.device'], 'id-2');
  await forgetDevice();
  const off = phone({}, ['push.not_enabled']);
  await registerDevice(off.api, off.source, 'agency/one', off.store, off.id).sent;
  assert.equal(off.said.length, 1);
  await forgetDevice();
});

/** A phone whose person signed out with no network: neither the removal nor the giving back worked. */
async function leftOffline() {
  const p = phone();
  let offline = false;
  const forget = p.source.forget;
  const need = async () => { if (offline) throw new Error('no network'); };
  const source = { ...p.source, forget: async () => (await need(), forget()) };
  const api = { ...p.api, dropDevice: async (d: string) => (await need(), p.api.dropDevice(d)) };
  await registerDevice(api, source, 'agency/one', p.store, p.id).sent;
  offline = true;
  await forgetDevice();
  assert.deepEqual(p.said, ['put id-1 token-0 android'], 'nothing else got through');
  p.said.length = 0;
  return { ...p, source, api, online: () => void (offline = false) };
}

test('signed out with no network: the next person, of another agency, gets a token of their own', async () => {
  const p = await leftOffline();
  p.online();
  await registerDevice(p.api, p.source, 'other/two', p.store, p.id).sent;
  assert.deepEqual(p.said, ['token given back', 'put id-1 token-1 android'], 'THE TOKEN OF WHO SIGNED OUT OFFLINE SERVES THE NEXT PERSON');
  assert.equal(p.kept['s4.push.owner'], 'other/two');
  await forgetDevice();
});

test('while the token of who left cannot be given back, nobody is registered', async () => {
  const p = await leftOffline();
  await registerDevice(p.api, p.source, 'other/two', p.store, p.id).sent;
  p.change('token-changed');
  await tick();
  assert.deepEqual(p.said, [], 'REGISTERED BEFORE THE OLD TOKEN WAS GIVEN BACK');
  assert.equal(p.kept['s4.push.owner'], '-', 'the next start tries again');
  p.online();
  await forgetDevice();
});

test('signed out with no network: the next start gives the token back with nobody signed in, once', async () => {
  const p = await leftOffline();
  await giveBackLeft(p.source, p.store);
  p.online();
  await giveBackLeft(p.source, p.store);
  await giveBackLeft(p.source, p.store);
  assert.deepEqual(p.said, ['token given back'], 'THE TOKEN LIVES ON WITH NOBODY SIGNED IN');
  // a page open to everyone beside somebody signed in takes nothing from them
  await registerDevice(p.api, p.source, 'agency/one', p.store, p.id).sent;
  p.said.length = 0;
  await giveBackLeft(p.source, p.store);
  assert.deepEqual(p.said, [], 'A PUBLIC PAGE TAKES THE TOKEN OF WHO IS SIGNED IN');
  await forgetDevice();
});

test('the next person waits for a token still on its way back', async () => {
  const p = phone();
  await registerDevice(p.api, p.source, 'agency/one', p.store, p.id).sent;
  p.said.length = 0;
  let land = () => {};
  const forget = p.source.forget;
  const slow = { ...p.source, forget: async () => (await new Promise<void>((r) => (land = r)), forget()) };
  registerDevice(p.api, slow, 'agency/one', p.store, p.id);
  await tick();
  p.said.length = 0;
  const left = forgetDevice();
  const next = registerDevice(p.api, p.source, 'other/two', p.store, p.id);
  await tick();
  assert.ok(!p.said.some((x) => x.startsWith('put')), 'THE NEXT PERSON DOES NOT WAIT FOR THE OLD TOKEN');
  land();
  await Promise.all([left, next.sent]);
  assert.equal(p.said.filter((x) => x.startsWith('put')).join(), 'put id-1 token-1 android');
  assert.equal(p.kept['s4.push.owner'], 'other/two');
  await forgetDevice();
});

test('a token that comes after another person is shown is registered for nobody', async () => {
  const p = phone();
  let give = (_: string) => {};
  const slow = registerDevice(p.api, { ...p.source, token: () => new Promise<string>((r) => (give = r)) }, 'agency/one', p.store, p.id);
  await tick();
  slow.stop();
  await registerDevice(p.api, p.source, 'agency/two', p.store, p.id).sent;
  await forgetDevice();
  give('token-late');
  await slow.sent;
  assert.ok(!p.said.some((x) => x.includes('token-late')), 'A LATE TOKEN IS SENT FOR WHO IS NO LONGER SHOWN');
});
