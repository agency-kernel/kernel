// A row action's look (G-THEME-16): `icon` and `tone` on a command or call action reach the screen document, and the
// native renderer colours a toned action's border and label (it draws no icons yet). The web icon-only button and its
// iconButton.* colours are checked in the browser (test/e2e/action-look.spec.ts).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement as h } from 'react';
import { compileScreen, walkDoc } from '@s4/compiler';
import { CallAction, CommandAction } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';
import { html, recordsCtx } from './native-render.ts';

const { RowAction } = await import('../../native/src/blocks/kit.tsx');
const { ThemeCtx } = await import('../../native/src/registry.tsx');

test('a row action keeps its icon and tone in the document; one without them has neither', () => {
  const { bundle, errors } = bundleFor('oakridge-tutoring', (f: any) => {
    const visit = (n: any) => {
      if (n?.id === 'list') {
        n.props.row_actions[0] = { ...n.props.row_actions[0], icon: 'trash', tone: 'danger' };
        n.props.row_actions[1] = { ...n.props.row_actions[1], icon: 'check' };
      }
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(f.pages['page.learners'].layout);
  });
  assert.deepEqual(errors, []);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const { doc } = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route: 'page.learners' });
  let acts: any[] = [];
  walkDoc((doc as any).root, (n: any) => n.type === 'block' && n.id === 'list' && (acts = n.props.row_actions));
  const by = (c: string) => acts.find((a) => a.command === c);
  assert.equal(by('learner.archive').icon, 'trash');
  assert.equal(by('learner.archive').tone, 'danger');
  assert.equal(by('learner.reactivate').icon, 'check');
  assert.equal('tone' in by('learner.reactivate'), false);
  assert.equal('icon' in by('learner.assign_group') || 'tone' in by('learner.assign_group'), false);
});

test('icon and tone are names: the action schemas take them on command and call actions, nothing else', () => {
  const [command, call] = [CommandAction, CallAction];
  assert.ok(command.safeParse({ command: 'e.c', icon: 'trash', tone: 'danger' }).success);
  assert.ok(call.safeParse({ call: 'm.c', form: { route: 'page.x' }, icon: 'pencil', tone: 'primary' }).success);
  assert.equal(command.safeParse({ command: 'e.c', tone: { danger: true } }).success, false, 'a tone is a name');
  assert.equal(command.safeParse({ command: 'e.c', icon: 'x'.repeat(49) }).success, false, 'a name is short');
});

test('native: a toned row action has its tone colour on the border and the label; an untoned one keeps the defaults', () => {
  const theme = { 'color.status.danger': 'rgb(180, 0, 0)', 'color.surface.border': 'rgb(200, 200, 200)', 'color.text.default': 'rgb(20, 20, 20)', 'button.border': 'rgb(200, 200, 200)' };
  const row = { id: 'r1', can: { 'e.archive': true } };
  const draw = (a: any) => html(h(ThemeCtx.Provider, { value: theme }, h(RowAction, { a, ctx: recordsCtx(), row })));
  const toned = draw({ kind: 'command', command: 'e.archive', label: 'Archive', icon: 'trash', tone: 'danger' });
  assert.match(toned, /border-top-color:rgba\(180,0,0,1\.00\)/, 'the border takes the tone');
  assert.match(toned, /"color:rgba\(180,0,0,1\.00\)/, 'the label takes the tone');
  assert.match(toned, />Archive</, 'native draws no icons yet: the label stays');
  const plain = draw({ kind: 'command', command: 'e.archive', label: 'Archive', icon: 'trash' });
  assert.doesNotMatch(plain, /rgba\(180,0,0/);
  assert.match(plain, /border-top-color:rgba\(200,200,200,1\.00\)/);
});
