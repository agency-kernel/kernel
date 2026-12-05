// G21: a people list page's header carries two main actions side by side, "Invite" and "New learner", each a command
// action that opens its own form in a drawer over the list. Each is pruned like every other action: a principal who
// may not run the command sees no button. The invite form addresses an invitation to a directory person: the people
// picker sends the person's `actor_id` (the user id the kernel's `check_invitee` checks against the inviter's scope),
// with an email and an org unit. The one fix: a node-level command action with `form` (the header's) ran the command
// instead of opening its form; only table row actions honoured `form`. The runtime's `run` now opens the form route for
// every renderer. The documents are compiled here and served with page.route, the records API mocked, the people list
// answered from the directory fixture (test/people-fixture.ts).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const LINKED = 'q.people.linked';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

function withHeader(files: any) {
  files.tenant.queries[LINKED] = {
    entity: PEOPLE_ENTITY,
    kind: 'directory',
    fields: ['id', 'display_name', 'actor_id'],
    args: { 'f.status': 'active', 'is_not_empty.actor_id': 'true', sort: 'display_name' },
  };
  files.tenant.commands.push('invitation.create');
  // the manager invites and creates; the coordinator edits learners but runs neither command
  files.cedar.roles.manager.queries.push(LINKED);
  files.cedar.roles.manager.commands.push('invitation.create');
  files.cedar.roles.coordinator.queries.push(LINKED);
  const root = files.pages['page.learners'].layout;
  root.children.unshift({
    type: 'block',
    id: 'hdr',
    block: 'page-header@1',
    props: { title: 'Learners', subtitle: 'Everyone enrolled this term', icon: 'graduation-cap' },
    actions: [
      { command: 'invitation.create', form: { route: 'page.learners', args: { invite: '"1"' } }, label: 'Invite', presentation: 'button' },
      { command: 'learner.create', form: { route: 'page.learners', args: { new: '"1"' } }, label: 'New learner', presentation: 'button' },
    ],
  });
  root.children.push({
    type: 'region',
    id: 'inviter',
    label: 'Invite',
    drawer: { open_on: 'invite', close: { route: 'page.learners' } },
    children: [
      {
        type: 'block',
        id: 'invite_form',
        block: 'form@2',
        props: {
          entity: 'invitation',
          mode: 'create',
          title: 'Invite',
          command: 'invitation.create',
          on_success: { route: 'page.learners' },
          layout: [{ fields: [{ field: 'actor_id', picker: { query: LINKED, send: 'actor_id' } }, 'email', { field: 'org_unit_id', picker: { query: 'q.org_units.list' } }] }],
        },
      },
    ],
  });
  return files;
}

async function setUp(page: Page, role: 'manager' | 'coordinator') {
  const files = withHeader(structuredClone(loadTenant(TENANT)));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: { entity: string; body: any }[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      if (!dry) posts.push({ entity, body });
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'n9', ...body } } : { id: 'n9', ...body });
    }
    if (kind === 'records' && entity === PEOPLE_ENTITY && !id) return json(route, 200, fixtureAnswer(queryOfUrl(entity, u.searchParams)));
    if (kind === 'records' && entity === 'org_unit' && !id) return json(route, 200, { items: [{ id: '00000000-0000-4000-8000-000000000001', name: 'North site' }], total: 1, can: { create: false } });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  return posts;
}

const at = (role: string, args = '') => `${WEB}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/page.learners${args}`;

test('G21: the manager sees Invite and New learner side by side in the page header, each opening its own form', async ({ page }) => {
  await setUp(page, 'manager');
  await page.goto(at('manager'));
  const header = page.locator('[data-node="hdr"]');
  await expect(header.getByRole('heading', { level: 2, name: 'Learners' })).toBeVisible();
  const invite = header.getByRole('button', { name: 'Invite' });
  const create = header.getByRole('button', { name: 'New learner' });
  await expect(invite).toBeVisible();
  await expect(create).toBeVisible();
  const [a, b] = [await invite.boundingBox(), await create.boundingBox()];
  expect(Math.abs(a!.y - b!.y), 'the two actions sit on one row').toBeLessThan(4);

  await create.click();
  await expect(page.locator('[data-node="new_form"]'), 'New learner opens the learner form').toBeVisible();
  await expect(page.locator('[data-node="invite_form"]')).toHaveCount(0);
  await page.goto(at('manager'));
  await header.getByRole('button', { name: 'Invite' }).click();
  await expect(page.locator('[data-node="invite_form"]'), 'Invite opens the invitation form').toBeVisible();
  await expect(page.locator('[data-node="new_form"]')).toHaveCount(0);
});

test('G21: the invitation is addressed to a directory person: the picker sends their actor_id with the email', async ({ page }) => {
  const posts = await setUp(page, 'manager');
  await page.goto(at('manager', '?invite=1'));
  const form = page.locator('[data-node="invite_form"]');
  const picker = form.locator('#invite_form-actor_id');
  await picker.click();
  await picker.fill('Bram');
  await form.locator('.ref-options [role="option"]').filter({ hasText: 'Bram Sample' }).getByRole('button').click();
  await expect(picker).toHaveValue('Bram Sample');
  await form.getByLabel('Email').fill('bram@example.test');
  const site = form.locator('#invite_form-org_unit_id');
  await site.click();
  await form.locator('.ref-options [role="option"]').filter({ hasText: 'North site' }).getByRole('button').click();
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0].entity).toBe('invitation');
  expect(posts[0].body, 'the invitation names the person\'s user id, not the directory id').toEqual({
    actor_id: '00000000-0000-4000-8000-0000000ac002',
    email: 'bram@example.test',
    org_unit_id: '00000000-0000-4000-8000-000000000001',
  });
});

test('G21: a reader without the commands sees the header with no action', async ({ page }) => {
  await setUp(page, 'coordinator');
  await page.goto(at('coordinator'));
  const header = page.locator('[data-node="hdr"]');
  await expect(header.getByRole('heading', { level: 2, name: 'Learners' })).toBeVisible();
  await expect(header.getByRole('button')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Invite' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'New learner' })).toHaveCount(0);
});
