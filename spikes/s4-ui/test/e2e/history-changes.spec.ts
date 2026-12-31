// The old and new values in a record's history (fx-scr-timeline), web and native: the server's `changes` under their
// entry, a reference by the name the reader may see, never its id.
import { test, expect, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const NORTH = '018f0000-0000-7000-8000-000000000001';
const HIDDEN = '018f0000-0000-7000-8000-000000000002';
/** The entity's metadata, its delivery modes with words of their own. */
const worded = (entity: string) => {
  const m = meta(entity);
  return { ...m, fields: m.fields.map((f: any) => (f.name === 'delivery_mode' ? { ...f, options: [{ value: 'in_person', label: 'On site' }, { value: 'remote', label: 'By video' }] } : f)) };
};

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`history ${name}: what a change moved, from and to, in words`, async ({ page }) => {
    const files: any = structuredClone(loadTenant(TENANT));
    files.pages['page.sessions'] = { ...files.pages['page.sessions'], data: undefined, layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'trail', block: 'history@1', props: { query: 'q.session.history', args: { id: 'params.id' }, title: 'Trail' } }] } };
    delete files.pages['page.sessions'].data;
    const { bundle, errors } = buildBundle(core, files);
    expect(errors).toEqual([]);
    const client = core.clients.find((c) => c.id === 'web-1')!;
    const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
    await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
      const parts = new URL(route.request().url()).pathname.split('/');
      const size = parts.pop()!.replace('.json', '');
      return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
    });
    await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
    const asked: string[] = [];
    await page.route('**/v1/**', (route) => {
      const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
      if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...worded(entity), ...(entity === 'org_unit' ? { display: '{name}' } : {}) }) : json(route, 404, {});
      if (kind === 'history')
        return json(route, 200, {
          items: [
            { id: 'h2', at: '2027-01-25T10:00:00Z', action: 'update', by_me: true, cause: 'user', from_state: null, to_state: null, inputs: null, changes: [{ field: 'title', from: 'Maths', to: 'Fractions' }, { field: 'site_id', from: NORTH, to: HIDDEN }] },
            { id: 'h1', at: '2027-01-24T10:00:00Z', action: 'create', by_me: true, cause: 'user', from_state: null, to_state: 'planned', inputs: null, changes: [{ field: 'site_id', from: null, to: NORTH }, { field: 'starts_at', from: '2027-01-25T10:00:00Z', to: '2027-02-03T14:30:00Z' }, { field: 'delivery_mode', from: 'in_person', to: 'remote' }] },
          ],
          truncated: false,
        });
      if (kind === 'records' && entity === 'org_unit' && id) {
        asked.push(id);
        return id === NORTH ? json(route, 200, { id, name: 'North branch' }) : json(route, 404, { code: 'record.not_found', params: {} });
      }
      return json(route, 200, { items: [], total: 0, can: {} });
    });
    await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.sessions?id=o1`);
    const text = () => page.locator('body').innerText().then((t) => t.replace(/\s+/g, ' '));
    await expect.poll(text, 'THE HISTORY LEAVES OUT WHAT CHANGED').toContain('Maths → Fractions');
    await expect.poll(text).toContain('North branch → (not shown)');
    expect(await text(), `A TIME IS SHOWN AS THE SERVER STORES IT, ${name}`).toMatch(/Mon, Jan 25, 2027, .+ → Wed, Feb 3, 2027, /);
    expect(await text(), `AN OPTION IS SHOWN BY ITS CODE, ${name}`).toContain('On site → By video');
    expect(await text(), 'AN ID IS SHOWN IN THE HISTORY').not.toContain('018f0000');
    expect(asked.sort(), 'each name is read once').toEqual([NORTH, HIDDEN]);
  });
