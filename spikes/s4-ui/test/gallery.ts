// The gallery (ds-components): every block and every control of the design system on six pages, over made-up rows, in
// each look. It is a tenant like any other, built here from oakridge's files plus `gallery/*.yaml`, never a fixture
// tenant: `npm run gallery` writes and serves it for people, test/e2e/gallery.spec.ts reads it to prove a look hides
// nothing. Page files hold no look: the same pages are drawn in every one.
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { loadTenant } from '@s4/compiler';
import { addDirectoryQueries } from './session-create.ts';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from './people-fixture.ts';
import { blueprints, meta } from './e2e/blueprints.ts';

const yaml = (f: string) => parse(readFileSync(new URL(`../gallery/${f}`, import.meta.url), 'utf8'));
export const LOOKS = ['classic', 'modern'] as const;
export const GALLERY = 'oakridge-tutoring';
export const PAGES = ['page.controls', 'page.figures', 'page.filters', 'page.planning', 'page.messages', 'page.people'] as const;

/** Oakridge's files with the gallery's pages first, in a look and an agency's colour. */
export function galleryFiles(look: (typeof LOOKS)[number], color = '#b4441f'): any {
  const f: any = addDirectoryQueries(structuredClone(loadTenant(GALLERY)));
  const extra = yaml('data.yaml');
  Object.assign(f.tenant.queries, extra.queries);
  f.tenant.calls = [...new Set([...(f.tenant.calls ?? []), ...extra.calls])];
  f.tenant.commands = [...new Set([...f.tenant.commands, ...extra.commands])];
  f.tenant.link_hosts = [...f.tenant.link_hosts, ...extra.hosts];
  const all = f.cedar.roles.manager;
  all.queries = [...new Set([...all.queries, ...Object.keys(f.tenant.queries)])];
  all.commands = f.tenant.commands;
  all.calls = f.tenant.calls;
  for (const id of PAGES) f.pages[id] = yaml(`${id.slice(5)}.yaml`);
  const { items, ...shell } = yaml('navigation.yaml');
  const pages = PAGES.map((route, i) => ({ id: `g${i}`, label: f.pages[route].title, icon: ['settings', 'chart', 'search', 'calendar', 'video', 'users'][i], route }));
  Object.assign(f.navigation, shell, { items: [...pages, ...items] });
  f.theme = look === 'classic' ? f.theme : { ...f.theme, look, brand: { color }, defaults: { scheme: 'light', density: 'comfortable' } };
  return f;
}

const FIRST = ['Amina', 'Louis', 'Chloe', 'Noah', 'Ines', 'Hugo', 'Lea', 'Adam', 'Zoe', 'Sami', 'Emma', 'Paul'];
const LAST = ['Benali', 'Moreau', 'Dubois', 'Petit', 'Laurent', 'Garcia', 'Roux', 'Fournier', 'Girard', 'Lambert'];
const CAN = { edit: true, archive: true, reactivate: true, assign_group: true };
const learners = Array.from({ length: 23 }, (_, i) => ({
  id: `l-${i}`, version: 1, first_name: FIRST[i % 12], last_name: LAST[(i * 7) % 10], display_name: `${LAST[(i * 7) % 10]} ${FIRST[i % 12]}`, level: ['primary', 'middle', 'high', 'adult'][i % 4], mode: i % 2 ? 'remote' : 'in_person',
  status: i % 5 ? 'active' : 'archived', group_id: 'g-0', group_label: 'Group A', birth_date: '2012-04-02', email: `https://media.example.org/v/${i}`, notes: '', created_at: `2026-11-0${1 + (i % 9)}T09:00:00Z`, _can: CAN,
}));
const day = (h: number) => new Date(Date.UTC(2026, 10, 4, h)).toISOString();
const rows: Record<string, any[]> = {
  learner: learners,
  cohort: ['Group A', 'Group B', 'Group C'].map((name, i) => ({ id: `g-${i}`, name, version: 1 })),
  occurrence: ['Maths', 'French', 'Physics'].map((title, i) => ({ id: `o-${i}`, title, starts_at: day(9 + 2 * i), ends_at: day(10 + 2 * i), status: 'scheduled', time_zone: 'Europe/Paris', version: 1, _can: CAN })),
  availability: [{ id: 'w-1', party_id: 'p-1', weekday: 'mon', start_minute: 540, end_minute: 660, version: 1, _can: CAN }],
  option_value: ['First', 'Second', 'Third'].map((label, i) => ({ id: `v-${i}`, label, sort_order: (i + 1) * 10, status: 'active', version: 1, _can: CAN })),
  report_score: [['Half of 6?', '2', '3', 2], ['Half of 8?', '4', '5', 1]].map(([comment, attitude, section_id, score], i) => ({ id: `q-${i}`, comment, attitude, section_id, score })),
};
export const NOW = '2026-11-04T10:00:00Z';

/** The records API's answer to the gallery: made-up rows, the same for every look. A write is accepted, nothing kept. */
export function galleryAnswer(method: string, href: string): { status: number; body: unknown } {
  const u = new URL(href);
  const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
  const ok = (body: unknown) => ({ status: 200, body });
  if (method !== 'GET') return { status: 201, body: u.searchParams.has('dry_run') ? { dry_run: true, record: learners[1] } : { id: 'l-1', version: 2 } };
  if (kind === 'meta') return blueprints[entity] ? ok(meta(entity)) : { status: 404, body: {} };
  if (kind === 'languages') return ok({ offered: ['en', 'fr'], default: 'en' });
  if (kind === 'views') return ok({ items: [{ id: 'view-1', name: 'My view', role: null, mine: true, definition: {}, degraded: [] }] });
  if (kind === 'history') return ok({ items: [{ id: 'h-1', at: day(9), action: 'occurrence.create', by_me: true, cause: null, from_state: null, to_state: 'scheduled', inputs: {} }] });
  if (kind === 'inbox') return ok({ items: [{ id: 'm-1', entity: 'occurrence', record_id: 'o-1', template: 'moved', params: {}, text: 'A session moved to 11:00.', sent_at: day(8), read_at: null, read: false }], unread: 1, total: 1 });
  if (kind === 'drop-ins') return ok({ current: [{ id: 'd-1', title: 'Homework help', audience: 'pupils', starts_at: day(9), ends_at: day(10), time_zone: 'UTC', places: 6 }], next: { id: 'd-2', title: 'Exam questions', audience: 'pupils', starts_at: day(14), ends_at: day(15), time_zone: 'UTC', places: null } });
  if (kind === 'onboarding') return ok({ journey: 'guardian', label: 'Joining', status: 'open', status_label: 'Open', steps: [{ id: 's-1', label: 'Contract signed', state: 'completed', done_on: '2026-11-01' }, { id: 's-2', label: 'First session', state: 'available' }] });
  if (kind === 'settings') {
    const key = (k: string, label: string, type: string, value: unknown, o: string[] = []) => ({ key: k, type, label, value, source: 'tenant', default: value, min: null, max: null, options: o.map((v) => ({ value: v, label: v })), can_edit: true });
    return ok({ version: 1, items: [key('a.name', 'Shown name', 'text', 'Oakridge'), key('a.week', 'Week starts on', 'enum', 'mon', ['mon', 'sun']), key('a.rows', 'Rows on a page', 'int', 25)] });
  }
  // the board's read (`occurrences.assignment`): what is stored now and what is proposed, over made-up people
  if (kind === 'occurrences' && u.pathname.endsWith('/assignment'))
    return ok({
      version: 1,
      parts: [
        { occurrence_id: 'o-1a', provider_id: 'l-0', frozen: false, now: ['l-2', 'l-3'], pupils: [{ party_id: 'l-2', because: 'usual_pair' }, { party_id: 'l-3', because: 'even_load' }] },
        { occurrence_id: 'o-1b', provider_id: 'l-1', frozen: true, now: ['l-4'], pupils: [{ party_id: 'l-4', because: 'closed_part' }] },
      ],
      left: ['l-5'],
      truncated: false,
    });
  if (kind !== 'records') return { status: 404, body: { code: 'record.not_found' } };
  // who is signed in (the menu's name)
  if (entity === PEOPLE_ENTITY && u.searchParams.get('limit') === '1') return ok({ items: [{ id: 'me', display_name: 'Alexandra Konstantinopoulou-Vandenberghe', version: 1 }], total: 1, can: {} });
  if (entity === PEOPLE_ENTITY && !id) return ok(fixtureAnswer(queryOfUrl(PEOPLE_ENTITY, u.searchParams)));
  const all = rows[entity] ?? [];
  if (id === 'count') return ok({ total: all.length, by: { status: { active: 18, archived: 5 }, mode: { remote: 11, in_person: 12 }, level: { primary: 6, middle: 6, high: 6, adult: 5 } } });
  if (id) return all.some((r) => r.id === id) ? ok(all.find((r) => r.id === id)) : { status: 404, body: { code: 'record.not_found' } };
  const from = Number(u.searchParams.get('offset') ?? 0);
  return ok({ items: all.slice(from, from + Number(u.searchParams.get('limit') ?? 25)), total: all.length, can: { create: true } });
}
