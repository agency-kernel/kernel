// Where a person lands (fx-scr-landing): the agency's page for their sign-up state stands in for the home, and only then.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { forgetLanding, holdsSomething, homeDoc, landingOf, landingPage } from '@s4/runtime';
import { signOut } from '@s4/runtime/host';

const store = (): any => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k), key: (i: number) => [...m.keys()][i] ?? null, get length() { return m.size; } };
};
const doc = (page: string, children: unknown[] = [{ type: 'block', id: 'x', block: 'notice@1', props: {} }]): any => ({ kind: 'screen', page, root: { type: 'stack', id: 'r', children } });
const never = () => new Promise<never>(() => {});

test('only a page id is a landing page, null is the home, anything else is no answer', () => {
  assert.deepEqual([{ page: 'page.sign_up' }, { page: null }, { page: '../secret' }, { page: 3 }, {}, null, 'x'].map(landingOf), ['page.sign_up', null, undefined, undefined, undefined, undefined, undefined]);
});

test('without an answer in time the one kept for this person stands, for nobody else, until they sign out', async () => {
  const s = store();
  const at = (ask: () => Promise<any>, who = 'sub:ana') => landingPage(ask, 'agency', who, { store: s, waitMs: 20 });
  assert.equal(await at(never), null, 'nothing kept: the home');
  assert.equal(await at(async () => 'page.sign_up'), 'page.sign_up');
  for (const ask of [never, async () => { throw new Error('offline'); }, async () => undefined]) assert.equal(await at(ask), 'page.sign_up', 'AN OPENING WITHOUT NETWORK FORGETS THE LANDING PAGE');
  assert.equal(await at(never, 'sub:ben'), null, 'A LANDING PAGE KEPT FOR SOMEBODY ELSE IS USED');
  forgetLanding(s);
  assert.equal(await at(never), null, 'SIGN-OUT LEAVES THE LANDING PAGE ON THE DEVICE');
  await at(async () => 'page.sign_up');
  assert.equal(await at(async () => null), null);
  assert.equal(await at(never), null, 'A LANDING PAGE THAT ENDED COMES BACK WITHOUT NETWORK');
});

test('the home is its own whenever the landing page is not there or holds nothing for the reader', async () => {
  const own = () => Promise.resolve(doc('page.home'));
  const open = async (landing: string | null, read: (p: string) => Promise<any>) => {
    const h = await homeDoc(own(), Promise.resolve(landing), read);
    return [(h.doc as any).page, h.landed];
  };
  assert.deepEqual(await open('page.sign_up', async (p) => doc(p)), ['page.sign_up', 'page.sign_up']);
  assert.deepEqual(await open(null, async (p) => doc(p)), ['page.home', null]);
  assert.deepEqual(await open('page.gone', () => Promise.reject(new Error('404'))), ['page.home', null], 'A PAGE THAT IS NOT THERE BREAKS THE HOME');
  assert.deepEqual(await open('page.staff', async (p) => doc(p, [{ type: 'stack', id: 's', children: [] }])), ['page.home', null], 'SOMEBODY LANDS ON A PAGE WITH NOTHING FOR THEM');
  assert.equal(holdsSomething({ kind: 'update_required' } as any), false);
});

test('signing out forgets the landing page kept on the device', async () => {
  const s = store();
  const before = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { value: s, configurable: true });
  try {
    await landingPage(async () => 'page.sign_up', 'agency', 'sub:ana');
    s.setItem('s4.other', 'kept');
    assert.equal(s.length, 2);
    signOut({ sessionStorage: store(), location: { pathname: '/', assign: () => {} } });
    assert.deepEqual(Array.from({ length: s.length }, (_, i) => s.key(i)), ['s4.other'], 'SIGNING OUT LEAVES THE LANDING PAGE ON THE DEVICE');
  } finally {
    if (before) Object.defineProperty(globalThis, 'localStorage', before);
    else delete (globalThis as any).localStorage;
  }
});
