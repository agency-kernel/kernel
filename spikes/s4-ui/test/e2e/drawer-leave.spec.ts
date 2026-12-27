// G-PCM2-DRAWER: a route action from a drawer to another page with the same param name (`id`) leaves the page first.
// The page on screen keeps its own route args until the next page's document has arrived, so its drawer never reads
// the next page's id (a 404 and a console error before). oakridge's learner drawer gets an action to the cohorts page
// (`page.cohorts`, `id`); the cohorts document is answered late so the old page stays on screen a while. With split
// documents (G-PCW-58, rev9 #347) the cohorts document comes at once but names another texts file (a deploy changed one
// text), answered late: the old page stays on screen until then, and still keeps its own args.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant, splitTexts } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const NEXT_ID = 'c-other';

/** Opens a learner's drawer; returns the learner ids the page asked the records API for, in order. */
async function open(page: Page, base: string, split = false): Promise<{ learnerReads: string[]; learnerId: string }> {
  const files: any = structuredClone(loadTenant(TENANT));
  const record = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'record');
  const detail = record.children.find((n: any) => n.id === 'detail');
  detail.actions = [...(detail.actions ?? []), { route: 'page.cohorts', args: { id: `'${NEXT_ID}'` }, label: 'Open the cohort' }];
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  const learner = (files.data?.learner ?? files.data?.learners ?? [])[0] ?? { id: 'l-1', first_name: 'Ada', last_name: 'Example' };
  const learnerReads: string[] = [];
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, async (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const at = parts.pop()!;
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: at }).doc;
    if (split) {
      const { doc: own, texts } = splitTexts(doc);
      // the next page's document names another texts file, as after a deploy that changed one text
      const ref = at === 'page.cohorts' ? `${own.texts}-next` : own.texts!;
      textsOf.set(ref, texts);
      return json(route, 200, { ...own, texts: ref });
    }
    // the next page's document comes late: the page being left stays on screen meanwhile
    if (at === 'page.cohorts') await new Promise((r) => setTimeout(r, 800));
    return json(route, 200, doc);
  });
  const textsOf = new Map<string, Record<string, string>>();
  await page.route(`**/texts/${TENANT}/*.json`, async (route) => {
    const ref = new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', '');
    // the next page's texts come late
    if (ref.endsWith('-next')) await new Promise((r) => setTimeout(r, 800));
    return json(route, 200, textsOf.get(ref) ?? {});
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && id) {
      learnerReads.push(id);
      return id === learner.id ? json(route, 200, { ...learner, can: {} }) : json(route, 404, { error: 'not_found' });
    }
    if (kind === 'records' && id) return json(route, 200, { id, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?id=${encodeURIComponent(learner.id)}`);
  return { learnerReads, learnerId: learner.id };
}

for (const [name, base, split] of [['web', WEB, false], ['native', NATIVE, false], ['web', WEB, true], ['native', NATIVE, true]] as const)
  test(`G-PCM2-DRAWER ${name}${split ? ', split texts' : ''}: a drawer's route action to another page's id leaves the page before applying it`, async ({ page }) => {
    const errors: string[] = [];
    page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
    const { learnerReads, learnerId } = await open(page, base, split);
    const action = page.getByRole('button', { name: 'Open the cohort' }).or(page.getByRole('link', { name: 'Open the cohort' })).first();
    await expect(action).toBeVisible();
    expect(learnerReads, 'the drawer read its learner').toContain(learnerId);
    await action.click();
    await expect(page.getByRole('heading', { level: 1, name: 'Cohorts' })).toBeVisible();
    await page.waitForTimeout(1200);
    expect(learnerReads.filter((id) => id !== learnerId), `G-PCM2-DRAWER ${name}${split ? ' SPLIT TEXTS' : ''}: THE PAGE LEFT NEVER READS THE NEXT ID`).toEqual([]);
    expect(errors.filter((e) => /404|not_found/.test(e)), 'no 404 in the console').toEqual([]);
  });
