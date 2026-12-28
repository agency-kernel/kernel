// k-deploy-refresh part 2: open pages move to the version deployed at their next page change; an app older than its
// platform allows is told at once and asked to update only once nothing is in progress (runtime `deploy`).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createDeployWatch, deployLocation, olderVersion, type DeployDeps, type DeployState } from '@s4/runtime';

function watchOf(o: Partial<DeployDeps> = {}) {
  const states: DeployState[] = [];
  let clock = 0;
  const w = createDeployWatch({
    current: '1.4.0',
    platform: 'web',
    deployed: async () => '1.4.0',
    oldest: async () => ({}),
    free: async () => undefined,
    changed: (s) => states.push(s),
    now: () => clock,
    ...o,
  });
  return { w, states, tick: (ms: number) => (clock += ms) };
}

test('versions compare number by number, and what is not a version is never older', () => {
  assert.equal(olderVersion('1.4.0', '1.10.0'), true, 'DEPLOY: VERSIONS COMPARE AS TEXT');
  assert.equal(olderVersion('1.10.0', '1.4.0'), false);
  assert.equal(olderVersion('2.0.0', '1.99.99'), false);
  assert.equal(olderVersion('1.4.0', '1.4.0'), false, 'DEPLOY: A VERSION IS OLDER THAN ITSELF');
  assert.equal(olderVersion('1.4.0', '1.4.1'), true);
  for (const [a, b] of [
    ['1.4', '2.0.0'],
    ['1.4.0', 'v2.0.0'],
    ['', '1.0.0'],
  ])
    assert.equal(olderVersion(a, b), false, `DEPLOY: ${a} OLDER THAN ${b}`);
});

test('another version deployed: the next page change loads it; the same one or none read: drawn here', async () => {
  for (const [deployed, newer] of [
    ['1.5.0', true],
    ['1.3.0', true],
    ['1.4.0', false],
    [undefined, false],
  ] as const) {
    const { w } = watchOf({ deployed: async () => deployed });
    assert.equal(w.pageChange(), false, 'nothing known before the first check');
    await w.check();
    assert.equal(w.pageChange(), newer, `DEPLOY: WITH ${deployed} DEPLOYED THE NEXT PAGE IS ${newer ? 'NOT LOADED' : 'LOADED'}`);
  }
  const { w } = watchOf({ deployed: () => Promise.reject(new TypeError('Failed to fetch')) });
  await w.check();
  assert.equal(w.pageChange(), false, 'DEPLOY: A FAILED READ LOADS THE NEXT PAGE');
});

test('too old: told at once, asked to update only once no form holds unsaved input', async () => {
  let free!: () => void;
  const { w, states } = watchOf({ oldest: async () => ({ web: '2.1.0', ios: '1.0.0' }), free: () => new Promise<void>((r) => (free = r)) });
  await w.check();
  assert.equal(w.state().asking, false, 'DEPLOY: THE UPDATE IS ASKED OVER A FORM IN PROGRESS');
  assert.deepEqual(w.state(), { newer: false, tooOld: '2.1.0', asking: false }, 'DEPLOY: A TOO OLD APP IS NOT TOLD');
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(w.state().asking, false, 'DEPLOY: THE UPDATE IS ASKED OVER A FORM IN PROGRESS');
  free();
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(w.state().asking, true, 'DEPLOY: THE UPDATE IS NEVER ASKED');
  assert.equal(states.length, 2);
});

test("only this platform's oldest version counts, and a read that fails changes nothing", async () => {
  const { w } = watchOf({ oldest: async () => ({ ios: '9.0.0', android: '9.0.0' }) });
  await w.check();
  assert.equal(w.state().tooOld, null, "DEPLOY: ANOTHER PLATFORM'S OLDEST VERSION COUNTS");
  let answer: Record<string, string> | undefined = { web: '2.0.0' };
  const two = watchOf({ oldest: async () => answer, gap: 0 });
  await two.w.check();
  assert.equal(two.w.state().tooOld, '2.0.0');
  answer = undefined;
  await two.w.check();
  assert.equal(two.w.state().tooOld, '2.0.0', 'DEPLOY: A FAILED READ LETS A TOO OLD APP GO ON');
  answer = { web: '1.0.0' };
  await two.w.check();
  assert.deepEqual(two.w.state(), { newer: false, tooOld: null, asking: false }, 'DEPLOY: AN APP OLD NO MORE IS STILL STOPPED');
});

test('at most one check every gap, and none after a stop', async () => {
  let asked = 0;
  const { w, tick } = watchOf({ oldest: async () => (asked++, {}), gap: 1000 });
  await Promise.all([w.check(), w.check()]);
  w.pageChange();
  await w.check();
  assert.equal(asked, 1, 'DEPLOY: EACH PAGE CHANGE ASKS THE SERVER');
  tick(1000);
  await w.check();
  assert.equal(asked, 2, 'DEPLOY: NEVER ASKED AGAIN');
  w.stop();
  tick(1000);
  await w.check();
  assert.equal(asked, 2, 'DEPLOY: A STOPPED WATCH ASKS');
});

type L = { page: string; args: Record<string, string> };
/** A location that keeps its address; `back(l)` is the browser's own change of it. */
function fakeLocation(newer: () => boolean) {
  let at: L = { page: 'page.home', args: {} };
  const sets: L[] = [];
  const loads: (L | null)[] = [];
  const seen: string[] = [];
  let changed: () => void = () => undefined;
  const inner = {
    get: () => at,
    set: (l: L) => (sets.push(l), (at = l), changed()),
    subscribe: (fn: () => void) => ((changed = fn), () => undefined),
  };
  const loc = deployLocation(inner, { pageChange: newer }, (l) => loads.push(l));
  loc.subscribe(() => seen.push(at.page));
  return { loc, sets, loads, seen, back: (l: L) => ((at = l), changed()) };
}

test("the location loads the page from the server once a newer version is known, the browser's Back too", () => {
  let newer = false;
  const f = fakeLocation(() => newer);
  f.loc.set({ page: 'page.a', args: {} });
  assert.deepEqual([f.sets.length, f.loads.length, f.seen], [1, 0, ['page.a']], 'DEPLOY: THE SAME VERSION LOADS THE PAGE');
  newer = true;
  f.loc.set({ page: 'page.b', args: { id: '1' } });
  f.back({ page: 'page.home', args: {} });
  assert.deepEqual(f.loads, [{ page: 'page.b', args: { id: '1' } }, null], 'DEPLOY: A PAGE CHANGE KEEPS THE OLD VERSION');
  assert.deepEqual([f.sets.length, f.seen], [1, ['page.a']]);
});

test('new args on the page shown keep it, and what is typed in it, though a newer version is known', () => {
  const f = fakeLocation(() => true);
  f.loc.set({ page: 'page.home', args: { status: 'open' } });
  f.back({ page: 'page.home', args: { status: 'done' } });
  assert.deepEqual(f.loads, [], 'DEPLOY: NEW ARGS ON THE SAME PAGE LOAD IT FROM THE SERVER');
  assert.deepEqual(f.seen, ['page.home', 'page.home']);
  f.loc.set({ page: 'page.a', args: {} });
  assert.deepEqual(f.loads, [{ page: 'page.a', args: {} }], 'DEPLOY: A PAGE CHANGE KEEPS THE OLD VERSION');
});
