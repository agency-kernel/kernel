// Command labels (`command.<id>`) the renderer asks for at run time (a list's create button, a form's submit) reach the
// screen document, but only for the commands that document still names after pruning: a role never receives the label
// of a command it may not run.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const client = core.clients.find((c) => c.id === 'web-1')!;
const compile = (tenant: string, roles: string[], route: string, mutate?: Parameters<typeof bundleFor>[1]) => {
  const { bundle, errors } = bundleFor(tenant, mutate);
  assert.deepEqual(errors, []);
  return compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route }).doc as any;
};
/** Every command a document names, by key, wherever it sits. */
const commandsOf = (v: any, out = new Set<string>()): Set<string> => {
  if (Array.isArray(v)) v.forEach((x) => commandsOf(x, out));
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) typeof x === 'string' && k === 'command' ? out.add(x) : commandsOf(x, out);
  return out;
};
const labels = (doc: any) => Object.keys(doc.strings).filter((k) => k.startsWith('command.')).map((k) => k.slice('command.'.length));

test('a create button without its own label gets the command label, not a bare "+"', () => {
  for (const tenant of ['northwind-care', 'brightpath']) {
    const { bundle } = bundleFor(tenant);
    const role = bundle.files.tenant.roles.find((r: string) => commandsOf(compile(tenant, [r], 'page.planning').root).has('occurrence.create'));
    assert.ok(role, `${tenant}: some role sees the create button on page.planning`);
    const doc = compile(tenant, [role], 'page.planning');
    assert.equal(doc.strings['command.occurrence.create'], core.i18n.en['command.occurrence.create'], `${tenant}: label shipped`);
  }
});

test('every command label shipped belongs to a command the document names, for every role on every page', () => {
  for (const tenant of ['northwind-care', 'brightpath', 'oakridge-tutoring', 'lumen-learning']) {
    const { bundle, errors } = bundleFor(tenant);
    assert.deepEqual(errors, []);
    for (const role of bundle.files.tenant.roles)
      for (const route of Object.keys(bundle.pages)) {
        const doc = compileScreen(bundle, { roles: [role], size: 'expanded', client, locale: 'en', route }).doc as any;
        if (doc.kind !== 'screen') continue;
        const named = commandsOf(doc.root);
        const extra = labels(doc).filter((c) => !named.has(c));
        assert.deepEqual(extra, [], `${tenant} [${role}] ${route}: labels of commands not in the document`);
        const missing = [...named].filter((c) => `command.${c}` in core.i18n.en && !(`command.${c}` in doc.strings));
        assert.deepEqual(missing, [], `${tenant} [${role}] ${route}: commands named without their label`);
      }
  }
});

test('every command a page names has a label in core or tenant strings, in every locale, for every role and size', () => {
  const missing: string[] = [];
  for (const tenant of ['northwind-care', 'brightpath', 'oakridge-tutoring', 'lumen-learning']) {
    const { bundle, errors } = bundleFor(tenant);
    assert.deepEqual(errors, []);
    for (const locale of bundle.files.tenant.locales)
      for (const role of bundle.files.tenant.roles)
        for (const size of ['compact', 'expanded'] as const)
          for (const route of Object.keys(bundle.pages)) {
            const doc = compileScreen(bundle, { roles: [role], size, client, locale, route }).doc as any;
            if (doc.kind !== 'screen') continue;
            for (const c of commandsOf(doc.root)) if (!(`command.${c}` in bundle.strings[locale])) missing.push(`${tenant} ${locale} command.${c} (${route})`);
          }
  }
  assert.deepEqual([...new Set(missing.map((m) => m.replace(/ \(.*/, '')))], [], `commands named with no label, first at: ${missing[0] ?? ''}`);
});
