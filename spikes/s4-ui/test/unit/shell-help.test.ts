// The shell's help item (bo-help-content item 3): `kind: help` on a navigation item opens the web shell's help panel
// (GET /v1/help); a client without the panel follows the item's `href`, so a help item needs one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createRecordsApi } from '@s4/runtime';
import { Navigation, type ScreenDoc } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const clientOf = (id: string) => core.clients.find((c) => c.id === id)!;
const helpItem = (client: string) => {
  const { bundle, errors } = bundleFor('northwind-care');
  assert.deepEqual(errors, []);
  const nav = (compileScreen(bundle, { roles: ['coordinator'], size: 'large', client: clientOf(client), locale: 'en', route: 'page.team' }).doc as ScreenDoc).nav;
  return [...nav.items, ...nav.more].find((i) => i.id === 'help');
};

test('kind help is a navigation item kind', () => {
  const nav = { format: 'ui/1', id: 'n', pattern: {}, items: [{ id: 'h', label: 'Help', icon: 'help', kind: 'help', href: 'https://x.example' }] };
  assert.ok(Navigation.safeParse(nav).success);
});

test('the web document marks the help item; a native client keeps its link only', () => {
  const web = helpItem('web-1');
  assert.equal(web?.help, true, 'the web shell opens its panel');
  assert.equal(web?.href, 'https://help.northwind.example/carers');
  const native = helpItem('native-1.4');
  assert.equal(native?.help, undefined, 'a native client draws no panel');
  assert.equal(native?.href, 'https://help.northwind.example/carers');
});

test('a help item without a link is refused', () => {
  const { errors } = bundleFor('northwind-care', (f: any) => {
    const it = f.navigation.items.find((i: any) => i.id === 'help');
    delete it.href;
  });
  assert.ok(errors.some((e: any) => e.code === 'ui.nav.help_needs_href'), JSON.stringify(errors));
});

test('records API: help() asks GET /v1/help in the reader\'s language; a text that is no string is dropped; a refusal is an error', async () => {
  const calls: string[] = [];
  let status = 200;
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    calls.push(`${init?.method ?? 'GET'} ${url}`);
    if (status !== 200) return new Response(JSON.stringify({ code: 'access.denied', params: {} }), { status });
    return new Response(JSON.stringify({ link: 'https://help.example.test', phone: '+33 1 23 45 67 89', texts: { tutor: 'Appelez Nadia R.', parent: 7 }, chat: 'yes' }), { status: 200 });
  }) as typeof fetch;
  try {
    const api = createRecordsApi({ queries: {}, cedar: { roles: { a: { queries: [], commands: [], attributes: { capabilities: [] } } } } } as any, ['a'], '', 'tok', { locale: 'fr' });
    assert.deepEqual(await api.help(), { link: 'https://help.example.test', phone: '+33 1 23 45 67 89', texts: { tutor: 'Appelez Nadia R.' }, chat: false }, 'only `chat: true` offers the chat');
    assert.deepEqual(calls, ['GET /v1/help?locale=fr'], 'records help: GET /v1/help?locale=fr');
    status = 403;
    assert.ok('error' in (await api.help()), 'a refused read is an error, never an empty help');
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('records API: helpChat() posts the whole conversation to POST /v1/help/chat; a refusal is an error', async () => {
  const calls: { url: string; method?: string; body?: string }[] = [];
  let status = 200;
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    calls.push({ url, method: init?.method, body: init?.body as string });
    if (status !== 200) return new Response(JSON.stringify({ code: 'ai.switched_off', params: {} }), { status });
    return new Response(JSON.stringify({ text: 'Open the series.', cut_short: true }), { status: 200 });
  }) as typeof fetch;
  try {
    const api = createRecordsApi({ queries: {}, cedar: { roles: { a: { queries: [], commands: [], attributes: { capabilities: [] } } } } } as any, ['a'], '', 'tok', { locale: 'fr' });
    const said = [
      { from: 'person' as const, text: 'How?' },
      { from: 'assistant' as const, text: 'Like this.' },
      { from: 'person' as const, text: 'And then?' },
    ];
    assert.deepEqual(await api.helpChat(said), { text: 'Open the series.', cut_short: true });
    assert.equal(calls[0].url, '/v1/help/chat');
    assert.equal(calls[0].method, 'POST');
    assert.deepEqual(JSON.parse(calls[0].body!), { messages: said }, 'THE CONVERSATION NOT SENT WHOLE');
    status = 409;
    const refused = await api.helpChat(said);
    assert.ok('error' in refused && (refused.error as { code: string }).code === 'ai.switched_off', 'a refusal keeps its reason');
  } finally {
    globalThis.fetch = realFetch;
  }
});

test('records API: help(mode) tells the server which mode the app is in (PERM-0349)', async () => {
  const calls: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string) => (calls.push(url), new Response('{}'))) as typeof fetch;
  try {
    const api = createRecordsApi({ queries: {}, cedar: { roles: {} } } as any, ['a'], '', 'tok', { locale: 'fr' });
    await api.help('remote');
    await api.help('');
    assert.deepEqual(calls, ['/v1/help?locale=fr&mode=remote', '/v1/help?locale=fr'], 'HELP MODE: THE SERVER IS NOT TOLD THE MODE');
  } finally {
    globalThis.fetch = realFetch;
  }
});
