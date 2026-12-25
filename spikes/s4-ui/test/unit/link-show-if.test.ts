// G-PCL-25: a link action's `show_if` over the page scope reaches the page document, as a route's and a command's do,
// so the renderers can hold it; one decided at compile time (roles) drops the link where it fails.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { bundleFor, core } from './helpers.ts';

const header = (actions: unknown[]) => (f: any) => {
  // a link goes only to a host the tenant lists
  f.tenant.link_hosts = [...(f.tenant.link_hosts ?? []), 'example.test'];
  f.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'hdr', block: 'page-header@1', props: { title: 'Learners' }, actions });
};
const actionsOf = (b: any) => {
  const doc = compileScreen(b, { roles: ['manager'], size: 'large', client: core.clients[0], locale: 'en', route: 'page.learners' }).doc as any;
  let out: any[] = [];
  walkDoc(doc.root, (n: any) => n.id === 'hdr' && (out = n.actions));
  return out;
};

test('G-PCL-25: A LINK KEEPS ITS CLIENT-SIDE SHOW_IF IN THE DOCUMENT', () => {
  const { bundle, errors } = bundleFor('oakridge-tutoring', header([
    { link: 'https://example.test/help', label: 'Help', show_if: "params.tab == 'help'" },
    { route: 'page.learners', label: 'Again', show_if: "params.tab == 'help'" },
  ]));
  assert.deepEqual(errors, []);
  const acts = actionsOf(bundle);
  assert.equal(acts.find((a) => a.kind === 'link')?.show_if, "params.tab == 'help'", 'the link keeps its rule');
  assert.equal(acts.find((a) => a.kind === 'route')?.show_if, "params.tab == 'help'", 'as the route does');
});
