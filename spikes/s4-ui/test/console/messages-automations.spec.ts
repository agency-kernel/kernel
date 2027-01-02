import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

// The Messages page's automatic messages (GET /v1/settings/automations, crates/kernel/src/automations/doc.rs): each
// live flow in words, and the agency's changes drafted in `automations.off`, `automations.timing` and
// `automations.paused`, each whole.
const T1 = '00000000-0000-4000-8000-00000000a001';
const MESSAGES = `#/agency/${T1}/messages`;
const fixture = (name: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${name}.json`, import.meta.url), 'utf8'));
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? '{}'), `console.draft.${T1}`);
const flow = (page: Page, id: string) => page.locator(`[data-flow="${id}"]`);

/** The product build with its texts and an empty server draft; PUTs are kept. */
async function product(page: Page, automations: (r: import('@playwright/test').Route, saved: unknown[]) => unknown) {
  const saved: unknown[] = [];
  await page.route('**/v1/config/messages**', (r) => r.fulfill({ json: fixture('config-messages') }));
  await page.route('**/v1/settings/draft', (r) => (r.request().method() === 'PUT' ? (saved.push(r.request().postDataJSON()), r.fulfill({ json: {} })) : r.fulfill({ json: { version: 1, draft: null } })));
  await page.route('**/v1/settings/automations**', (r) => automations(r, saved));
  return saved;
}

test('each flow says its state, its timing in words and what the version keeps', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  await expect(page.getByRole('heading', { name: 'Automatic messages', level: 2 })).toBeVisible();
  const state = (id: string) => flow(page, id).getByTestId('flow-state');
  const when = (id: string) => flow(page, id).getByTestId('flow-timing');
  await expect(state('session_reminder')).toHaveText('On');
  await expect(when('session_reminder')).toHaveText('When: the day before');
  await expect(state('evening_reminder')).toHaveText('Paused by the agency');
  await expect(when('evening_reminder')).toHaveText('When: at 19:30 on Mon, Tue, Wed, Thu, Fri');
  await expect(when('report_section_overdue')).toHaveText('When: at the time itself');
  await expect(flow(page, 'report_section_overdue')).toContainText('This message is required: it keeps running.');
  // a platform pause is said, and cannot be lifted here
  await expect(state('session_cancelled')).toHaveText('Paused by the platform');
  await expect(flow(page, 'session_cancelled')).toContainText('Paused by the platform: it cannot be resumed here');
  await expect(flow(page, 'session_cancelled').getByRole('button', { name: 'Resume' })).toHaveCount(0);
  await expect(when('session_cancelled')).toHaveText('When: as soon as it happens');
  await expect(state('staff_report_digest')).toHaveText('On · Trial run: nothing is sent');
  await expect(flow(page, 'staff_report_digest')).toContainText('Your timing is not allowed by this version: the default is used.');
  // no burst without a server draft
  await expect(page.getByTestId('burst')).toHaveCount(0);
});

test('in French, the timing and the state words are French', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280, '?locale=fr');
  await expect(flow(page, 'session_reminder').getByTestId('flow-timing')).toHaveText('Quand : la veille');
  await expect(flow(page, 'evening_reminder').getByTestId('flow-state')).toHaveText("En pause par l'agence");
});

test('turning a flow off drafts automations.off whole, the agency\'s other entries kept; a required flow has no switch', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const sw = page.getByRole('switch', { name: 'Session reminder the day before: on' });
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  await sw.click();
  await expect(sw).toHaveAttribute('aria-checked', 'false');
  // the agency's other flow that is off stays in the value; a required flow it once listed is left out (the server
  // refuses a value that lists it: automations.not_optional)
  expect((await draft(page))['automations.off'], 'AUTOMATIC MESSAGES: A REQUIRED FLOW IS LEFT OUT OF automations.off').not.toContain('report_section_overdue');
  expect((await draft(page))['automations.off'], 'AUTOMATIC MESSAGES: THE OTHER FLOWS OF automations.off ARE KEPT').toEqual(['session_cancelled', 'session_reminder']);
  await expect(flow(page, 'session_reminder').getByTestId('flow-state')).toHaveText('Off: turned off by the agency');
  await expect(flow(page, 'session_reminder')).toContainText('Not live yet');
  // back on: the live value again, so nothing is drafted
  await sw.click();
  expect((await draft(page))['automations.off']).toBeUndefined();
  // only a flow the version lets the agency turn off has the switch
  for (const id of ['report_section_overdue', 'evening_reminder', 'staff_report_digest'])
    await expect(flow(page, id).getByRole('switch'), `AUTOMATIC MESSAGES: NO SWITCH ON ${id}`).toHaveCount(0);
  await expect(page.getByRole('switch')).toHaveCount(2);
  // a pause is the agency's list too, its paused flow kept
  await flow(page, 'session_reminder').getByRole('button', { name: 'Pause' }).click();
  expect((await draft(page))['automations.paused']).toEqual(['evening_reminder', 'session_reminder']);
});

test('an offset in its range drafts automations.timing with the other flows kept; one outside is refused on the page', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const days = flow(page, 'session_reminder').getByRole('spinbutton', { name: /^Days from the date, from -14 to -1/ });
  await expect(days).toHaveAttribute('min', '-14');
  await expect(days).toHaveAttribute('max', '-1');
  await days.fill('-2');
  expect((await draft(page))['automations.timing']).toEqual({ evening_reminder: { at: '19:30' }, session_reminder: { offset: { days: -2 } } });
  await expect(flow(page, 'session_reminder').getByTestId('flow-timing')).toHaveText('When: 2 days before');
  await flow(page, 'session_reminder').getByRole('spinbutton').fill('-15');
  await expect(flow(page, 'session_reminder').getByRole('alert')).toHaveText('Choose a whole number from -14 to -1: this one is not saved.');
  expect((await draft(page))['automations.timing'], 'AUTOMATIC MESSAGES: AN OFFSET OUT OF RANGE IS NOT DRAFTED').toEqual({ evening_reminder: { at: '19:30' }, session_reminder: { offset: { days: -2 } } });
  // a flow whose timing is not changeable shows it as text only
  await expect(flow(page, 'report_section_overdue').locator('input')).toHaveCount(0);
});

test('typed key by key, an offset is saved as typed and the field keeps the focus', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const days = flow(page, 'session_reminder').getByRole('spinbutton');
  await days.click();
  await days.press('ControlOrMeta+a');
  // "-1" is in range on the way to "-12": the field must stay the same one
  await page.keyboard.type('-12');
  await expect(days, 'AUTOMATIC MESSAGES: THE OFFSET KEEPS THE FOCUS WHILE TYPING').toBeFocused();
  await expect(days).toHaveValue('-12');
  expect((await draft(page))['automations.timing'], 'AUTOMATIC MESSAGES: A TYPED OFFSET IS SAVED AS TYPED').toEqual({ evening_reminder: { at: '19:30' }, session_reminder: { offset: { days: -12 } } });
  await expect(flow(page, 'session_reminder').getByTestId('flow-timing')).toHaveText('When: 12 days before');
});

test('product build: a flow timed in days or minutes shows only the unit its timing uses', async ({ page }) => {
  const saved = await product(page, (r) => {
    const doc = fixture('settings-automations');
    // the pack's reminders take either unit
    for (const f of doc.flows) if (f.id === 'session_reminder') f.changeable.offset.minutes = { min: -180, max: -1 };
    return r.fulfill({ json: doc });
  });
  await open(page, LIVE, MESSAGES, 1280);
  const reminder = flow(page, 'session_reminder');
  const days = reminder.getByRole('spinbutton', { name: /^Days from the date/ });
  const minutes = reminder.getByRole('spinbutton', { name: /^Minutes from the time/ });
  await expect(days).toHaveValue('-1');
  await expect(minutes).toHaveValue('');
  await minutes.fill('-60');
  await expect.poll(() => JSON.stringify(saved.at(-1))).toContain('"minutes":-60');
  await expect(reminder.getByTestId('flow-timing')).toHaveText('When: 1 hour before');
  await expect(days, 'AUTOMATIC MESSAGES: A UNIT NO LONGER USED SHOWS NO NUMBER').toHaveValue('');
  // back to the day before, the declared timing: nothing is drafted for the flow any more
  await days.fill('-1');
  await expect(reminder.getByTestId('flow-timing')).toHaveText('When: the day before');
  await expect(minutes, 'AUTOMATIC MESSAGES: A UNIT NO LONGER USED SHOWS NO NUMBER').toHaveValue('');
});

test('typed key by key, a time is saved as typed and the field keeps the focus', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const at = flow(page, 'evening_reminder').getByLabel('Time, from 16:00 to 20:00');
  await at.focus();
  // hours, minutes, then the half of the day: 05:15 PM over 19:30
  await page.keyboard.type('0515P');
  await expect(at, 'AUTOMATIC MESSAGES: THE TIME KEEPS THE FOCUS WHILE TYPING').toBeFocused();
  await expect(at).toHaveValue('17:15');
  expect((await draft(page))['automations.timing'], 'AUTOMATIC MESSAGES: A TYPED TIME IS SAVED AS TYPED').toEqual({ evening_reminder: { at: '17:15' } });
});

test('a schedule\'s time within its range and its weekdays, at least one', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const evening = flow(page, 'evening_reminder');
  const at = evening.getByLabel('Time, from 16:00 to 20:00');
  await expect(at).toHaveValue('19:30');
  await at.fill('20:30');
  await expect(evening.getByRole('alert')).toHaveText('Choose a time from 16:00 to 20:00: this one is not saved.');
  expect((await draft(page))['automations.timing']).toBeUndefined();
  await at.fill('17:15');
  expect((await draft(page))['automations.timing']).toEqual({ evening_reminder: { at: '17:15' } });
  await evening.getByRole('checkbox', { name: 'Fri' }).uncheck();
  expect((await draft(page))['automations.timing']).toEqual({ evening_reminder: { at: '17:15', days: ['mon', 'tue', 'wed', 'thu'] } });
  await expect(evening.getByTestId('flow-timing')).toHaveText('When: at 17:15 on Mon, Tue, Wed, Thu');
  for (const d of ['Mon', 'Tue', 'Wed']) await evening.getByRole('checkbox', { name: d }).uncheck();
  await expect(evening.getByRole('checkbox', { name: 'Thu' })).toBeDisabled();
});

test('product build: a drafted timing is read again, and the burst the server answers is said', async ({ page }) => {
  let reads = 0;
  const saved = await product(page, (r, saved) => {
    reads++;
    const doc = fixture('settings-automations');
    // the server works the burst out from the draft it holds
    if (saved.some((s) => 'automations.timing' in (s as { changes: object }).changes))
      for (const f of doc.flows) f.burst = f.id === 'session_reminder' ? 2 : f.id === 'evening_reminder' ? 1 : 0;
    return r.fulfill({ json: doc });
  });
  await open(page, LIVE, MESSAGES, 1280);
  await expect(page.getByTestId('burst')).toHaveCount(0);
  await flow(page, 'session_reminder').getByRole('spinbutton').fill('-3');
  await expect.poll(() => saved.length).toBe(1);
  await expect.poll(() => reads, { message: 'AUTOMATIC MESSAGES: A SAVED TIMING READS THE ROUTE AGAIN' }).toBeGreaterThanOrEqual(2);
  await expect(flow(page, 'session_reminder').getByTestId('burst'), 'AUTOMATIC MESSAGES: THE BURST OF A DRAFTED TIMING IS SHOWN').toHaveText('What will happen: Publishing these changes makes 2 messages due at once.');
  await expect(flow(page, 'evening_reminder').getByTestId('burst')).toHaveText('What will happen: Publishing these changes makes 1 message due at once.');
  // a flow with none says nothing
  await expect(page.getByTestId('burst')).toHaveCount(2);
});

test('send a test is not connected: disabled, said, and no recipient shown', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const buttons = page.locator('.automatic').getByRole('button', { name: 'Send a test' });
  await expect(buttons).toHaveCount(5);
  for (const b of await buttons.all()) await expect(b, 'AUTOMATIC MESSAGES: A TEST SEND WITHOUT ITS ROUTE IS DISABLED').toBeDisabled();
  await expect(page.getByTestId('test-not-connected')).toHaveText('Not connected: sending a test of an automatic message, and who receives each one, are not available here yet.');
});

test('product build: the route answering 404 shows not connected, and the texts still work', async ({ page }) => {
  const saved = await product(page, (r) => r.fulfill({ status: 404, json: { code: 'route.not_found', status: 404 } }));
  await open(page, LIVE, MESSAGES, 1280);
  const section = page.locator('.automatic');
  await expect(section.locator('[data-state="not-connected"]'), 'AUTOMATIC MESSAGES: A MISSING ROUTE IS NOT CONNECTED').toContainText('GET /v1/settings/automations');
  await expect(section.getByRole('alert')).toHaveCount(0);
  await page.getByRole('group', { name: 'Channel' }).getByRole('button', { name: 'SMS' }).click();
  await page.getByRole('textbox', { name: 'Text' }).fill('Moved: {title}');
  await expect.poll(() => JSON.stringify(saved.at(-1))).toContain('Moved: {title}');
});

test('a flow that always runs offers no pause, and one that sends no message is listed apart', async ({ page }) => {
  await open(page, FIXTURES, MESSAGES, 1280);
  const apart = (id: string) => page.locator(`[data-testid="quiet-head"] ~ [data-flow="${id}"]`);
  await expect(page.getByTestId('quiet-head')).toContainText('Tasks that send no message');
  await expect(apart('guest_retention'), 'AUTOMATIC MESSAGES: A FLOW THAT SENDS NOTHING IS LISTED APART').toHaveCount(1);
  for (const id of ['session_reminder', 'evening_reminder', 'report_section_overdue', 'session_cancelled', 'staff_report_digest']) {
    await expect(apart(id), `AUTOMATIC MESSAGES: ${id} SENDS, SO IT IS LISTED WITH THE MESSAGES`).toHaveCount(0);
  }
  const quiet = flow(page, 'guest_retention');
  await expect(quiet.getByRole('button', { name: 'Pause' }), 'AUTOMATIC MESSAGES: A FLOW THAT ALWAYS RUNS OFFERS NO PAUSE').toHaveCount(0);
  await expect(quiet).toContainText('Always runs: it cannot be paused');
  await expect(quiet.getByRole('button', { name: 'Send a test' })).toHaveCount(0);
  await expect(flow(page, 'session_reminder').getByRole('button', { name: 'Pause' })).toHaveCount(1);
});

test('a schedule with no weekday runs every day; an old pause of a flow that now always runs leaves with the next change', async ({ page }) => {
  const doc = fixture('settings-automations');
  doc.flows.find((f: { id: string }) => f.id === 'guest_retention').paused.tenant = true;
  const saved = await product(page, (r) => r.fulfill({ json: doc }));
  await open(page, LIVE, MESSAGES, 1280);
  await expect(flow(page, 'guest_retention').getByTestId('flow-timing'), 'AUTOMATIC MESSAGES: NO WEEKDAY IS EVERY DAY').toHaveText('When: every day at 03:00');
  await flow(page, 'session_reminder').getByRole('button', { name: 'Pause' }).click();
  await expect.poll(() => JSON.stringify(saved.at(-1) ?? null)).toContain('session_reminder');
  expect(JSON.stringify(saved.at(-1)), 'AUTOMATIC MESSAGES: A FLOW THAT ALWAYS RUNS IS LEFT OUT OF automations.paused').not.toContain('guest_retention');
});
