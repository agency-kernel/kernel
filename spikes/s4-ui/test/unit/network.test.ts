// RULE-MOBUI-070: what counts as no network. A browser says it; on a phone's app a request that met no network does, and
// the next answer takes it back. What is not known is online.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, isOffline, noteReached, watchNetwork } from '@s4/runtime';

const as = (onLine: boolean | undefined, run: () => unknown): Promise<void> => {
  const was = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { value: onLine === undefined ? {} : { onLine }, configurable: true });
  const back = () => (was ? Object.defineProperty(globalThis, 'navigator', was) : Reflect.deleteProperty(globalThis, 'navigator'));
  return Promise.resolve(run()).then(() => {}).finally(back);
};

test('a browser says it itself; what is not known is online', () =>
  as(false, () => assert.equal(isOffline(), true))
    .then(() => as(true, () => (noteReached(false), assert.equal(isOffline(), false, 'A SERVER THAT IS DOWN READS AS NO NETWORK'))))
    .then(() => as(undefined, () => (noteReached(true), assert.equal(isOffline(), false)))));

test('on a phone: no network after a request that met none, back with the next answer', () =>
  as(undefined, async () => {
    let told = 0;
    const stop = watchNetwork(() => told++);
    const was = globalThis.fetch;
    const api = createRecordsApi({ tenant: 't', api: 'records', queries: { q: { entity: 'a', fields: ['id'] } } } as any, ['r'], '', '');
    try {
      globalThis.fetch = (async () => Promise.reject(new TypeError('Network request failed'))) as any;
      await assert.rejects(api.languages());
      assert.equal(isOffline(), true, 'A PHONE WITHOUT NETWORK READS AS ONLINE');
      globalThis.fetch = (async () => new Response('{}', { status: 500 })) as any;
      await api.languages();
      assert.equal(isOffline(), false, 'AN ANSWER DOES NOT TAKE IT BACK');
      assert.equal(told, 2);
    } finally {
      stop();
      globalThis.fetch = was;
    }
  }));
