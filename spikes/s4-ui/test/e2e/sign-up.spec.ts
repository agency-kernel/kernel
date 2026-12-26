// k-signup-screen in the browser, web and native: a person signed in at the identity provider who is nobody in the
// agency opens its sign-up form (never the app's refusal), ticks the consent that names the terms version the server
// answered and links their text (kmob #147), sends it, and lands on the waiting page, which every later visit opens until staff answer. A member opens the app as before and
// never spends the sign-up read. The server here is the test's own (page.route): the inbox read answers who the
// person is, GET /v1/sign-up the terms and the person's own open request, POST /v1/sign-up files it.
import { test, expect, type Page, type Route } from '@playwright/test';
import { NATIVE, url, WEB } from './util.ts';
import { signIn } from '../sign-in';

const AT = { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.sessions' };
const REQUEST = '7d1e0a52-3f4b-4c6d-8e9f-0a1b2c3d4e5f';
const json = (r: Route, status: number, body: unknown) => r.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

const TERMS = 'https://example.test/terms';
const CONSENT = 'I accept the terms of Oakridge Tutoring (version v3)';

type Seen = { reads: number; posts: Record<string, unknown>[]; other: string[]; who: 'nobody' | 'member'; termsUrl: string | null; version: string; declined: boolean };
async function server(page: Page, who: 'nobody' | 'member'): Promise<Seen> {
  const seen: Seen = { reads: 0, posts: [], other: [], who, termsUrl: TERMS, version: 'v3', declined: false };
  await page.route('**/v1/**', async (r) => {
    const u = new URL(r.request().url());
    if (u.pathname === '/v1/inbox') return seen.who === 'member' ? json(r, 200, { items: [], total: 0 }) : json(r, 403, { code: 'identity.not_member' });
    if (u.pathname === '/v1/sign-up' && r.request().method() === 'GET') {
      seen.reads++;
      return json(r, 200, { terms_version: seen.version, terms_url: seen.termsUrl, open_request: seen.posts.length && !seen.declined ? REQUEST : null });
    }
    if (u.pathname === '/v1/sign-up' && r.request().method() === 'POST') {
      seen.posts.push(r.request().postDataJSON());
      return json(r, 201, { id: REQUEST });
    }
    if (seen.who === 'nobody') return seen.other.push(`${r.request().method()} ${u.pathname}`), json(r, 403, { code: 'identity.not_member' });
    if (u.pathname.startsWith('/v1/meta/')) return json(r, 404, {});
    return json(r, 200, { items: [], total: 0, can: {} });
  });
  return seen;
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`${kind}: nobody in the agency signs up, then waits, on this visit and the next`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'nobody');
    await page.goto(url(base, AT, client));
    await expect(page.getByText('You are signed in, but not yet part of this organisation.'), `${kind}: NOBODY GETS THE FORM`).toBeVisible();
    await expect(page.getByText('Sessions', { exact: true }), `${kind}: NOT THE APP'S PAGES`).toHaveCount(0);
    if (kind === 'web') {
      await page.getByLabel('Your name').fill('Sam Doe');
      await page.getByRole('radio', { name: 'A tutor' }).check();
      await page.getByRole('radio', { name: 'Online' }).check();
    } else {
      await page.getByLabel('Your name').fill('Sam Doe');
      await page.getByText('A tutor', { exact: true }).click();
      await page.getByText('Online', { exact: true }).click();
    }
    await expect(page.getByText('Terms version'), `${kind}: THE TERMS ARE TICKED, NEVER TYPED`).toHaveCount(0);
    // rev6 kmob #142 MUST 1: the form names the terms and links their text, and sends no consent unticked
    await expect(page.getByRole('checkbox', { name: CONSENT }), `${kind}: THE FORM NAMES THE TERMS ACCEPTED`).toBeVisible();
    await expect(page.getByRole('link', { name: 'Read the terms' }), `${kind}: THE TERMS TEXT IS LINKED`).toHaveAttribute('href', TERMS);
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByText('Tick the box to accept the terms before sending'), `${kind}: AN UNTICKED CONSENT IS ASKED FOR`).toBeVisible();
    expect(seen.posts, `${kind}: NOTHING IS SENT UNTICKED`).toEqual([]);
    await page.getByRole('checkbox', { name: CONSENT }).click();
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByText('A coordinator will look at your request'), `${kind}: A FILED REQUEST WAITS`).toBeVisible();
    expect(seen.posts).toEqual([{ name: 'Sam Doe', account_type: 'tutor', track: 'remote', terms_version: 'v3' }]);
    await page.goto(url(base, AT, client));
    await expect(page.getByText('A coordinator will look at your request'), `${kind}: THE NEXT VISIT WAITS TOO`).toBeVisible();
    await expect(page.getByLabel('Your name')).toHaveCount(0);
    expect(seen.posts).toHaveLength(1);
    // nor the agency's languages (f-app-language): the shell reads them for members only
    expect(seen.other.filter((r) => r.startsWith('GET /v1/languages')), `${kind}: A NEWCOMER READS NO LANGUAGES`).toEqual([]);
    // the app's own pages are never fetched for them first: no read the server can only refuse
    expect(seen.other.filter((r) => !r.startsWith('GET /v1/screens/')), `${kind}: NOBODY READS THE APP'S PAGES`).toEqual([]);
    // nor the agency's published screen changes (k-overlay-in-apps): members' reads too
    expect(seen.other, `${kind}: NOBODY READS THE LIVE SCREEN CHANGES`).toEqual([]);
  });

  test(`${kind}: a member never sees the form nor spends the sign-up read`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'member');
    await page.goto(url(base, AT, client));
    await expect(page.getByRole('heading', { name: 'Sessions', level: 1 }), `${kind}: A MEMBER OPENS THE APP`).toBeVisible();
    await expect(page.getByText('You are signed in, but not yet part of this organisation.')).toHaveCount(0);
    expect(seen.reads, `${kind}: A MEMBER NEVER ASKS FOR THE SIGN-UP`).toBe(0);
  });

  // rev6 kmob #142: the sign-up holds a newcomer on their page (Back, an address typed by hand), and lets go of a
  // person staff accepted
  test(`${kind}: Back and a typed address keep a newcomer on their page; once accepted, a reload opens the app`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'nobody');
    await page.goto(url(base, AT, client));
    await expect(page.getByLabel('Your name'), `${kind}: THE NEWCOMER IS MOVED TO THE FORM`).toBeVisible();
    // an address typed by hand leads back to the form
    await page.evaluate(() => (location.hash = '#/page.sessions'));
    await expect(page.getByLabel('Your name'), `${kind}: A TYPED ADDRESS LEADS TO THE FORM`).toBeVisible();
    expect(new URL(page.url()).hash).toMatch(/^#\/page\.signup\b/);
    await page.getByLabel('Your name').fill('Sam Doe');
    if (kind === 'web') await page.getByRole('radio', { name: 'A parent' }).check();
    else await page.getByText('A parent', { exact: true }).click();
    await page.getByRole('checkbox', { name: CONSENT }).click();
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByText('A coordinator will look at your request'), `${kind}: THE FILED FORM STAYS ON THE WAITING PAGE`).toBeVisible();
    // Back from the waiting page: the request is filed, so the form never shows again
    await page.goBack();
    await expect(page.getByText('A coordinator will look at your request'), `${kind}: BACK KEEPS THE WAITING PAGE`).toBeVisible();
    await expect(page.getByLabel('Your name')).toHaveCount(0);
    // staff accept the request: the reload the page asks for opens the app, not the waiting page
    seen.who = 'member';
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Sessions', level: 1 }), `${kind}: AN ACCEPTED PERSON OPENS THE APP`).toBeVisible();
    await expect(page.getByText('A coordinator will look at your request')).toHaveCount(0);
    expect(new URL(page.url()).hash).not.toContain('signup');
  });

  // kmob #147: a terms version whose text has no address yet takes no consent; the form says so and posts nothing
  test(`${kind}: terms not published yet, the form says sign-up is not open and sends nothing`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'nobody');
    seen.termsUrl = null;
    await page.goto(url(base, AT, client));
    await expect(page.getByText('Sign-up is not open yet'), `${kind}: AN UNPUBLISHED TEXT CLOSES THE FORM`).toBeVisible();
    await expect(page.getByLabel('Your name')).toHaveCount(0);
    await expect(page.getByRole('checkbox', { name: CONSENT })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Save' }), `${kind}: NOTHING TO SEND`).toHaveCount(0);
    expect(seen.posts).toEqual([]);
  });

  // rev6 kmob #174 MUST 1: the waiting page opened by a reload is no filing in this tab; a declined person gets the form
  test(`${kind}: staff decline the request, the reload the page asks for shows the form again`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'nobody');
    seen.posts.push({ filed: 'before' });
    await page.goto(url(base, AT, client));
    await expect(page.getByText('A coordinator will look at your request'), `${kind}: AN OPEN REQUEST WAITS`).toBeVisible();
    seen.declined = true;
    await page.reload();
    await expect(page.getByLabel('Your name'), `${kind}: A DECLINED PERSON GETS THE FORM BACK`).toBeVisible();
    await expect(page.getByText('A coordinator will look at your request')).toHaveCount(0);
  });

  // rev6 kmob #174 MUST 2: the terms named and linked are the server's, never the address's
  test(`${kind}: the form names the server's terms, whatever the address says`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    await signIn(page, 'provider-token');
    const seen = await server(page, 'nobody');
    await page.goto(url(base, AT, client));
    await expect(page.getByRole('checkbox', { name: CONSENT })).toBeVisible();
    // the agency moves to v4: a reload of the form names v4, not the v3 its address held
    seen.version = 'v4';
    await page.reload();
    const V4 = 'I accept the terms of Oakridge Tutoring (version v4)';
    await expect(page.getByRole('checkbox', { name: V4 }), `${kind}: A RELOAD NAMES THE AGENCY'S NEW TERMS`).toBeVisible();
    // a crafted link: the right version, another text; the form links the agency's own
    await page.evaluate(() => (location.hash = '#/page.signup?terms_version=v4&terms_url=https%3A%2F%2Felsewhere.test%2Fother'));
    await expect(page.getByRole('link', { name: 'Read the terms' }), `${kind}: A LINK NEVER NAMES ANOTHER TEXT`).toHaveAttribute('href', TERMS);
    await expect(page.getByRole('checkbox', { name: V4 })).toBeVisible();
    // and the agency publishes nothing: the same link does not open the form
    seen.termsUrl = null;
    await page.reload();
    await page.evaluate(() => (location.hash = '#/page.signup?terms_version=v4&terms_url=https%3A%2F%2Felsewhere.test%2Fother'));
    await expect(page.getByText('Sign-up is not open yet'), `${kind}: NO LINK OPENS AN UNPUBLISHED FORM`).toBeVisible();
    await expect(page.getByRole('button', { name: 'Save' })).toHaveCount(0);
    expect(seen.posts).toEqual([]);
  });
}
