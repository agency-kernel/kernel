// k-contact-verify-screen, web and native: a person checks the email of their own record with a code. The records API is
// mocked; it answers as the kernel's contact codes do (crates/server/src/contact_codes.rs): a send answers `{}`, a wrong
// code `identity.code_invalid`, a right one marks the contact proved, which the next read of the record shows. The edge's
// rate limit reads as its wait, in words, and the send waits that long.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const QUERY = 'q.individual.mine';
const CODE = '482913';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(
  page: Page,
  base: string,
  firstSend: { status: number; body: unknown } = { status: 200, body: {} },
  can = { edit: false, self_update: true },
  popups?: (at: string) => Promise<object>,
) {
  const files: any = structuredClone(loadTenant(TENANT));
  if (popups) files.navigation.popups = true;
  files.tenant.queries[QUERY] = {
    entity: 'individual',
    kind: 'one',
    fields: ['id', 'email', 'email_proven_at'],
    params: { id: 'string' },
    args: { self: 'true' },
  };
  files.cedar.roles.coordinator.queries = [...files.cedar.roles.coordinator.queries, QUERY];
  // on the learners page, over the person's own record (`self=true`)
  files.pages['page.learners'].layout.children.unshift({
    type: 'block',
    id: 'contact',
    block: 'contact-proof@1',
    props: { query: QUERY, args: { id: 'params.me' }, field: 'email' },
  });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = {
    tenant: TENANT,
    commands: files.tenant.commands,
    cedar: files.cedar,
    rows: files.data,
    api: files.tenant.api ?? 'mock',
    queries: files.tenant.queries,
  };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  let me = { id: 'p1', email: 'tia@example.test', email_proven_at: null as string | null, version: 4, _can: can };
  const posts: { path: string; body: any }[] = [];
  let sends = 0;
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, sub] = u.pathname.split('/').filter(Boolean);
    if (popups && kind === 'popups' && entity === 'now')
      return popups(u.searchParams.get('at')!).then((a) => json(route, 200, { popup: null, banners: [], ...a }));
    if (kind === 'popups') return json(route, 200, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'individual' && id === 'p1' && sub === 'contact-code') {
      const body = route.request().postDataJSON();
      posts.push({ path: u.pathname, body });
      if (u.pathname.endsWith('/check')) {
        if (body.code !== CODE) return json(route, 422, { code: 'identity.code_invalid', params: {} });
        me = { ...me, email_proven_at: '2026-12-29T10:00:00Z', version: me.version + 1 };
        return json(route, 200, {});
      }
      sends++;
      return sends === 1 ? json(route, firstSend.status, firstSend.body) : json(route, 200, {});
    }
    if (kind === 'records' && entity === 'individual' && id === 'p1') return json(route, 200, me);
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.learners?me=p1`);
  return { posts };
}

for (const [name, base] of [
  ['web', WEB],
  ['native', NATIVE],
] as const) {
  test(`contact proof ${name}: a code is sent to the person's own email, a wrong one is said, the right one proves it`, async ({ page }) => {
    const { posts } = await setUp(page, base);
    const block = page.getByRole('region', { name: 'Check your Email' });
    await expect(block.getByText('tia@example.test', { exact: true })).toBeVisible();
    await expect(block.getByText('Not checked')).toBeVisible();
    await block.getByRole('button', { name: 'Send a code' }).click();
    await expect(block.getByText('A code was sent to tia@example.test')).toBeVisible();
    // the next code waits: each send counts against the record's hourly sends
    await expect(block.getByRole('button', { name: /New code in \d+ s/ }), `${name}: THE NEXT CODE WAITS`).toBeDisabled();
    const box = block.getByRole('textbox', { name: 'Code' });
    // a partial code is never sent, though return is pressed in the box (each refused check costs a try)
    await box.fill('12');
    await box.press('Enter');
    await box.fill('111111');
    await block.getByRole('button', { name: 'Check', exact: true }).click();
    await expect(block.getByRole('alert')).toContainText('This code is wrong, used or expired; ask for a new one');
    await box.fill(CODE);
    await block.getByRole('button', { name: 'Check', exact: true }).click();
    await expect(block.getByText('Checked', { exact: true }), `${name}: THE RIGHT CODE PROVES IT`).toBeVisible();
    await expect(block.getByRole('button', { name: 'Send a code' })).toHaveCount(0);
    expect(posts, `${name}: ONE POST EACH, A PARTIAL CODE NEVER SENT`).toEqual([
      { path: '/v1/records/individual/p1/contact-code', body: { field: 'email' } },
      { path: '/v1/records/individual/p1/contact-code/check', body: { field: 'email', code: '111111' } },
      { path: '/v1/records/individual/p1/contact-code/check', body: { field: 'email', code: CODE } },
    ]);
  });

  test(`contact proof ${name}: no popup over a code being typed; it shows once the code is checked (ADR 036)`, async ({ page }) => {
    let give = () => {};
    const typed = new Promise<void>((r) => (give = r));
    const popup = { id: 'p', revision: 1, as: 'dialog', blocking: false, title: 'Sessions', text: 'Two to complete', params: {}, actions: [], snooze: false };
    await setUp(page, base, undefined, undefined, async (at) => (at === 'sign_in' ? (await typed, { popup }) : {}));
    const block = page.getByRole('region', { name: 'Check your Email' });
    await block.getByRole('button', { name: 'Send a code' }).click();
    const box = block.getByRole('textbox', { name: 'Code' });
    await box.fill('48');
    const asked = page.waitForResponse((r) => r.url().includes('/popups/now'));
    give();
    await asked;
    await page.waitForTimeout(300);
    await expect(page.getByRole('dialog'), `${name}: A POPUP OPENED OVER A CODE BEING TYPED`).toHaveCount(0);
    await box.fill(CODE);
    await block.getByRole('button', { name: 'Check', exact: true }).click();
    await expect(block.getByText('Checked', { exact: true })).toBeVisible();
    await expect(page.getByRole('dialog', { name: 'Sessions' }), `${name}: THE CHECKED CODE STILL HOLDS THE POPUP`).toBeVisible({ timeout: 3000 });
  });

  test(`contact proof ${name}: the edge's rate limit reads as its wait, in words, and the send waits`, async ({ page }) => {
    const block = page.getByRole('region', { name: 'Check your Email' });
    const { posts } = await setUp(page, base, { status: 429, body: { code: 'edge.rate_limited', params: { class: 'auth', scope: 'ip', retry_after: 30 } } });
    await block.getByRole('button', { name: 'Send a code' }).click();
    await expect(block.getByRole('alert'), `${name}: THE LIMIT IN WORDS`).toContainText('Too many requests: try again in 30 seconds');
    await expect(block.getByRole('button', { name: 'Send a code' }), `${name}: THE LIMIT HOLDS THE SEND`).toBeDisabled();
    expect(posts).toHaveLength(1);
  });

  test(`contact proof ${name}: on a record not their own, the contact's state and nothing to send`, async ({ page }) => {
    const block = page.getByRole('region', { name: 'Check your Email' });
    const { posts } = await setUp(page, base, undefined, { edit: true, self_update: false });
    await expect(block.getByText('Not checked')).toBeVisible();
    await expect(block.getByRole('button', { name: 'Send a code' }), `${name}: NOT OFFERED ON ANOTHER'S RECORD`).toHaveCount(0);
    expect(posts).toEqual([]);
  });
}
