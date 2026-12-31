import { StrictMode, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { readSelection, signOut, takeToken } from '@s4/runtime/host';
import { LangContext, pickLanguage, SAVED_LANGUAGE, strings, useLang } from './i18n';
import { LanguageChoice, Nav, OperatorBanner, Tabs } from './nav';
import { NotConnected, Resourced } from './pages/state';
import { PlatformHome, type Overview } from './pages/platform-home';
import { PacksPage, type Packs } from './pages/packs';
import { SettingsPage, type Explain } from './pages/settings';
import { MessagesPage, type MessagesConfig } from './pages/messages';
import { AutomaticMessages, TIMING, useChanges, type AutomationsDoc } from './pages/automations';
import { RolesPage, type AccessMap } from './pages/roles';
import { PopupsPage, type Docs } from './pages/popups';
import { PublishPage, type Versions } from './pages/publish';
import { useScreenDraft } from './pages/publish-screens';
import { OverviewPage } from './pages/overview';
import type { FailedMessages } from './pages/home';
import type { AuditPage } from './pages/activity';
import { ModulesPage, type ModulesConfig } from './pages/modules';
import { FiguresPage, type Goals, type Metrics } from './pages/figures';
import { ThemePage } from './pages/theme';
import type { ThemeConfig } from './theme-model';
import { Activity } from './pages/activity';
import { TenantsPage, type Added, type TenantList, type TenantRow } from './pages/tenants';
import { SupportPage, type OperatorList } from './pages/support';
import { JoinPage, joining } from './pages/join';
import { HealthPage, type Health } from './pages/health';
import type { OperatorRequests } from './pages/operator-requests';
import { LimitsPage, type PlatformValues } from './pages/limits';
import { AgencySupportPage, type AgencyGrants } from './pages/agency-support';
import { ConnectionsPage, type Connections, type Secrets } from './pages/connections';
import type { Grants } from './pages/access';
import { useDraft } from './draft';
import { applyTokens, useAgencyLook } from './tokens';
import { ChangeBar } from './changebar';
import { PAGES, route, type Where } from './routes';
import { ScreensPage } from './screens/page';
import { HelpPage } from './screens/help';
import { TerminologyPage } from './screens/terminology';
import { SharedListsPage } from './screens/lists';
import { FormsPage } from './screens/forms';
import { FiltersPage } from './screens/filters';
import { PublicPagesPage } from './screens/public';
import { checkAccess, FIXTURES, useResource, type Loaded, type Resource } from './source';
import './styles.css';

// The token first: a sign-in hands it over in the fragment, which the hash router would otherwise read as a route.
const token = takeToken(window);
const sel = readSelection(location.search);

function useWhere(): Where {
  const last = useRef<Where | undefined>(undefined);
  const read = () => {
    const r = route(location.hash, sel.tenant, last.current);
    last.current = r.where;
    // an old or partial address: the address bar shows where the console really is (no new history entry)
    if (r.redirect) history.replaceState(null, '', `${location.pathname}${location.search}${r.redirect}`);
    return r.where;
  };
  const [w, setW] = useState(read);
  useEffect(() => {
    const on = () => setW(read());
    addEventListener('hashchange', on);
    return () => removeEventListener('hashchange', on);
  }, []);
  return w;
}

function SignedOut() {
  const { t } = useLang();
  return (
    <main className="signed-out">
      <section className="card">
        <h1>{t('signin.title')}</h1>
        <p>{t('signin.body')}</p>
        {/* the site's start page runs the identity flow (tenant discovery, then the provider), which hands the token
            back in the fragment (takeToken) */}
        <a className="btn primary" href="/">
          {t('signin.action')}
        </a>
        <LanguageChoice />
      </section>
    </main>
  );
}

function Console({ token }: { token: string }) {
  const { t, locale } = useLang();
  const where = useWhere();
  const [open, setOpen] = useState(false);
  const agency = where.console === 'agency' ? where.agency : '';
  // the agency list is the platform team's: an agency's own console never asks for it
  const read = useResource<TenantList>('tenants', token, '', '', where.console === 'platform' || (where.console === 'agency' && where.operator));
  // an agency as the server answered a change, over the list as it was read: the list and the agency's card agree
  const [changed, setChanged] = useState<Record<string, TenantRow>>({});
  const onChanged = useCallback((r: TenantRow) => setChanged((c) => ({ ...c, [r.id]: r })), []);
  // the last agency added and its invitation, shown until the next one: no route gives an invitation again
  const [added, setAdded] = useState<Added | null>(null);
  const onAdded = useCallback((a: Added) => { onChanged(a.tenant); setAdded(a); }, [onChanged]);
  const list = useMemo<Loaded<TenantList>>(
    () => {
      if (read.state !== 'ok') return read;
      // an agency added here is not in the list as it was read: it follows it
      const added = Object.values(changed).filter((c) => !read.data.items.some((r) => r.id === c.id));
      return { state: 'ok', data: { items: [...read.data.items.map((r) => changed[r.id] ?? r), ...added] } };
    },
    [read, changed],
  );
  const name = (list.state === 'ok' && list.data.items.find((r) => r.id === agency)?.name) || agency;
  useEffect(() => setOpen(false), [where]);
  const draft = useDraft(agency, token);
  // the agency's console draws in its live theme, read again after each publish
  const look = useResource<ThemeConfig>('theme', token, agency, locale, where.console === 'agency', draft.published);
  const layout = useRef<HTMLDivElement>(null);
  useAgencyLook(layout, where.console === 'agency' && look.state === 'ok' ? look.data : null);

  const page = PAGES.find((p) => p.console === where.console && p.id === where.page) ?? PAGES[0];
  const title = where.console === 'platform' ? t('console.platform') : where.operator ? name : t('console.agency');
  return (
    <div ref={layout} className={`layout ${where.console}`}>
      <header className="brand">
        <span className="logo" aria-hidden="true" />
        <span className="name">{title}</span>
        <button type="button" className="menu" aria-expanded={open} aria-controls="console-nav" onClick={() => setOpen(!open)}>
          ☰<span className="sr-only">{t('nav.label')}</span>
        </button>
      </header>
      <Nav where={where} t={t} open={open} onSignOut={() => signOut(window)} />
      <main className="content">
        {where.console === 'agency' && where.operator && <OperatorBanner name={name} t={t} />}
        {FIXTURES && (
          <p className="fixture-banner" role="note">
            {t('fixture.banner')}
          </p>
        )}
        {where.console === 'agency' && !['publish', 'screens', 'terminology', 'help', 'lists', 'forms', 'filters', 'public'].includes(where.page) && <ChangeBar draft={draft.draft} connected={draft.connected} server={draft.server} agency={agency} />}
        <Tabs where={where} t={t} />
        <h1>{t(page.label)}</h1>
        {where.console === 'agency' && where.page === 'screens' ? (
          <ScreensPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'terminology' ? (
          <TerminologyPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'help' ? (
          <HelpPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'filters' ? (
          <FiltersPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'public' ? (
          <PublicPagesPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'forms' ? (
          <FormsPage key={agency} token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'lists' ? (
          <SharedListsPage token={token} tenant={agency} locale={locale} />
        ) : where.console === 'agency' && where.page === 'home' ? (
          <Overview tenants={where.operator ? list : undefined} tenant={agency} draft={draft} />
        ) : (
          <PageBody page={page.resource} endpoint={page.endpoint} list={list} onChanged={onChanged} added={added} onAdded={onAdded} tenant={agency} draft={draft} />
        )}
      </main>
    </div>
  );
}

function PageBody({ page, endpoint, list, onChanged, added, onAdded, tenant, draft }: {
  page: Resource | undefined;
  endpoint: string | undefined;
  list: Loaded<TenantList>;
  onChanged: (r: TenantRow) => void;
  added: Added | null;
  onAdded: (a: Added) => void;
  tenant: string;
  draft: ReturnType<typeof useDraft>;
}) {
  const { t, locale } = useLang();
  if (page === 'tenants') return <Agencies list={list} onChanged={onChanged} added={added} onAdded={onAdded} />;
  if (page === 'settings') return <Settings tenant={tenant} draft={draft} />;
  if (page === 'theme') return <Theme tenant={tenant} draft={draft} />;
  if (page === 'modules') return <Modules tenant={tenant} draft={draft} />;
  if (page === 'metrics') return <Figures tenant={tenant} draft={draft} />;
  if (page === 'messages') return <Messages tenant={tenant} draft={draft} />;
  // one page per agency, as the Screens pages: nothing read or typed for the last one can show or publish here
  if (page === 'versions') return <Publish key={tenant} tenant={tenant} draft={draft} />;
  if (page === 'connections') return <AgencyConnections tenant={tenant} />;
  if (page === 'operators') return <Support list={list} />;
  if (page === 'values') return <Limits />;
  if (page === 'health') return <PlatformConnections />;
  if (page === 'overview') return <PlatformOverview />;
  if (page === 'packs') return <Versions list={list} />;
  if (page === 'grants') return <AgencySupport tenant={tenant} />;
  if (page === 'roles') return <Roles tenant={tenant} />;
  if (page === 'popups') return <Popups tenant={tenant} />;
  return <NotConnected t={t} endpoint={endpoint} />;
}

function Versions({ list }: { list: Loaded<TenantList> }) {
  const { t, locale } = useLang();
  // the packs this server runs: the platform's, so no X-Tenant; the agency list comes from the shell
  const v = useResource<Packs>('packs', token, '', locale);
  return <PacksPage v={v} list={list} t={t} token={token} />;
}

function PlatformOverview() {
  const { t, locale } = useLang();
  // the platform team's own numbers and log: no agency, so no X-Tenant; Try again reads the numbers again
  const [again, setAgain] = useState(0);
  const v = useResource<Overview>('overview', token, '', locale, true, again);
  const log = useResource<AuditPage>('audit', token, '', locale, true, again);
  return <PlatformHome v={v} log={log} t={t} locale={locale} again={() => setAgain((n) => n + 1)} />;
}

function Limits() {
  const { t, locale } = useLang();
  const [again, setAgain] = useState(0);
  const v = useResource<PlatformValues>('values', token, '', locale, true, again);
  // only a platform admin changes a platform value (operators.cedar values-edit); the server decides all the same
  const team = useResource<OperatorList>('operators', token, '', locale);
  const admin = team.state === 'ok' && team.data.items.some((o) => o.you && o.role === 'platform_admin');
  return <LimitsPage v={v} t={t} token={token} admin={admin} changed={() => setAgain((n) => n + 1)} />;
}

function AgencySupport({ tenant }: { tenant: string }) {
  const { t, locale } = useLang();
  const [again, setAgain] = useState(0);
  const v = useResource<AgencyGrants>('grants', token, tenant, locale, true, again);
  return <AgencySupportPage key={tenant} v={v} t={t} locale={locale} token={token} tenant={tenant} changed={() => setAgain((n) => n + 1)} />;
}

function PlatformConnections() {
  const { t, locale } = useLang();
  // the platform team's own list: no agency, so no X-Tenant; Try again reads it again
  const [again, setAgain] = useState(0);
  const v = useResource<Health>('health', token, '', locale, true, again);
  return <HealthPage v={v} t={t} locale={locale} again={() => setAgain((n) => n + 1)} />;
}

function Agencies({ list, onChanged, added, onAdded }: { list: Loaded<TenantList>; onChanged: (r: TenantRow) => void; added: Added | null; onAdded: (a: Added) => void }) {
  const { t, locale } = useLang();
  // who is asking: only a platform admin may add, suspend or let back in an agency (operators.cedar)
  const team = useResource<OperatorList>('operators', token, '', locale);
  const admin = team.state === 'ok' && team.data.items.some((o) => o.you && o.role === 'platform_admin');
  return <TenantsPage v={list} t={t} locale={locale} token={token} admin={admin} onChanged={onChanged} added={added} onAdded={onAdded} />;
}

function Settings({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<Explain>('settings', token, tenant, locale, true, draft.published);
  const versions = useResource<Versions>('versions', token, tenant, locale, true, draft.published);
  return <SettingsPage key={tenant} v={v} t={t} edit={draft} versions={versions} />;
}

function Theme({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<ThemeConfig>('theme', token, tenant, locale);
  return <ThemePage v={v} t={t} tenant={tenant} locale={locale} edit={draft} />;
}

/** The agency's goals for the figures it follows (`metrics.goals`). */
function Figures({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<Metrics>('metrics', token, tenant, locale);
  const stored = useResource<Goals | null>('goals', token, tenant, locale, true, draft.published);
  return <FiguresPage key={tenant} v={v} stored={stored} t={t} edit={draft} />;
}

function Modules({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<ModulesConfig>('modules', token, tenant, locale);
  return <ModulesPage v={v} t={t} edit={draft} />;
}

/** The agency's popups; who they are for goes by the roles' plain names (GET /v1/settings/access). */
function Popups({ tenant }: { tenant: string }) {
  const { t, locale } = useLang();
  const v = useResource<Docs>('popups', token, tenant, locale);
  const r = useResource<AccessMap>('roles', token, tenant, locale);
  return (
    <Resourced v={v} t={t}>
      {(docs) => (
        <Resourced v={r} t={t}>
          {(m) => <PopupsPage docs={docs} roles={{ names: m.roles, labels: m.labels.roles }} t={t} locale={locale} token={token} tenant={tenant} />}
        </Resourced>
      )}
    </Resourced>
  );
}

function Roles({ tenant }: { tenant: string }) {
  const { t, locale } = useLang();
  const v = useResource<AccessMap>('roles', token, tenant, locale);
  const check = Object.assign((r: string, e: string, a: string) => checkAccess(token, tenant, locale, r, e, a), { locale });
  return <RolesPage v={v} t={t} check={check} />;
}

function Messages({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<MessagesConfig>('messages', token, tenant, locale);
  // the burst is the server's, from the draft it holds: read again once a changed timing is saved there
  const timingSaved = useChanges(JSON.stringify(draft.saved[TIMING] ?? null));
  const flows = useResource<AutomationsDoc>('automations', token, tenant, locale, true, draft.published + timingSaved);
  return (
    <div className="messages-page">
      <MessagesPage v={v} t={t} edit={draft} />
      <AutomaticMessages v={flows} t={t} edit={draft} />
    </div>
  );
}

function Overview({ tenants, tenant, draft }: { tenants: Loaded<TenantList> | undefined; tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const settings = useResource<Explain>('settings', token, tenant, locale);
  const modules = useResource<ModulesConfig>('modules', token, tenant, locale);
  const messages = useResource<MessagesConfig>('messages', token, tenant, locale);
  const versions = useResource<Versions>('versions', token, tenant, locale, true, draft.published);
  const failed = useResource<FailedMessages>('failed', token, tenant, locale);
  // the last change follows a publish, as the versions do
  const audit = useResource<AuditPage>('agencyAudit', token, tenant, locale, true, draft.published);
  const s = useMemo(() => ({ tenants, settings, modules, messages, versions, failed, audit }), [tenants, settings, modules, messages, versions, failed, audit]);
  return <OverviewPage s={s} t={t} tenant={tenant} locale={locale} edit={draft} />;
}

function Support({ list }: { list: Loaded<TenantList> }) {
  const { t, locale } = useLang();
  // the platform team's own list: no agency, so no X-Tenant
  const [again, setAgain] = useState(0);
  // a removal can take effect at once: the team is read again with the requests
  const v = useResource<OperatorList>('operators', token, '', locale, true, again);
  const grants = useResource<Grants>('support', token, '', locale, true, again);
  const requests = useResource<OperatorRequests>('requests', token, '', locale, true, again);
  return <SupportPage team={v} grants={grants} requests={requests} changed={() => setAgain((n) => n + 1)} t={t} locale={locale} token={token} agencies={list} />;
}

function AgencyConnections({ tenant }: { tenant: string }) {
  const { t, locale } = useLang();
  const [again, setAgain] = useState(0);
  const changed = useCallback(() => setAgain((n) => n + 1), []);
  const v = useResource<Connections>('connections', token, tenant, locale, true, again);
  const keys = useResource<Secrets>('secrets', token, tenant, locale, true, again);
  const texts = useResource<MessagesConfig>('messages', token, tenant, locale);
  return <ConnectionsPage key={tenant} v={v} keys={keys} texts={texts} t={t} locale={locale} token={token} tenant={tenant} changed={changed} />;
}

function Publish({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const { t, locale } = useLang();
  const v = useResource<Versions>('versions', token, tenant, locale, true, draft.published);
  const settings = useResource<Explain>('settings', token, tenant, locale);
  const theme = useResource<ThemeConfig>('theme', token, tenant, locale);
  const modules = useResource<ModulesConfig>('modules', token, tenant, locale);
  const messages = useResource<MessagesConfig>('messages', token, tenant, locale);
  const sources = useMemo(() => ({ settings, theme, modules, messages }), [settings, theme, modules, messages]);
  const screens = useScreenDraft(token, tenant);
  return (
    <PublishPage v={v} sources={sources} t={t} tenant={tenant} locale={locale} edit={draft} screens={screens}>
      {/* a new log per agency: nothing asked for the last one can land in this one */}
      <Activity key={tenant} t={t} locale={locale} token={token} agency={tenant} />
    </PublishPage>
  );
}

const savedLanguage = () => {
  try {
    return localStorage.getItem(SAVED_LANGUAGE);
  } catch {
    return null;
  }
};

/** The console in its language: chosen once at start (pickLanguage), then by the person, without a reload. */
function App() {
  const [locale, setLocaleNow] = useState(() => pickLanguage(location.search, savedLanguage(), navigator.languages ?? [navigator.language]));
  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);
  const setLocale = useCallback((code: string) => {
    try {
      localStorage.setItem(SAVED_LANGUAGE, code);
    } catch {
      // private browsing: the choice holds until the tab closes
    }
    // an address that names a language keeps naming the chosen one, so a reload opens in it
    const p = new URLSearchParams(location.search);
    if (p.has('locale')) {
      p.set('locale', code);
      history.replaceState(history.state, '', `${location.pathname}?${p}${location.hash}`);
    }
    setLocaleNow(code);
  }, []);
  const lang = useMemo(() => ({ t: strings(locale), locale, setLocale }), [locale, setLocale]);
  // an invitation's link: the invited person is no operator yet, so it opens outside the console; followed on each
  // hash change, so the link to the console after joining opens it
  const [invitation, setInvitation] = useState(() => joining(location.hash));
  useEffect(() => {
    const on = () => setInvitation(joining(location.hash));
    addEventListener('hashchange', on);
    return () => removeEventListener('hashchange', on);
  }, []);
  return <LangContext.Provider value={lang}>{!token ? <SignedOut /> : invitation ? <JoinPage id={invitation} token={token} t={lang.t} /> : <Console token={token} />}</LangContext.Provider>;
}

applyTokens(document.documentElement);
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
