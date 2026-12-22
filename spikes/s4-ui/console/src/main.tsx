import { StrictMode, useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { readSelection, signOut, takeToken } from '@s4/runtime/host';
import { strings } from './i18n';
import { Nav, OperatorBanner, Tabs } from './nav';
import { NotConnected } from './pages/state';
import { SettingsPage, type Explain } from './pages/settings';
import { MessagesPage, type MessagesConfig } from './pages/messages';
import { PublishPage, type Versions } from './pages/publish';
import { OverviewPage } from './pages/overview';
import { ModulesPage, type ModulesConfig } from './pages/modules';
import { ThemePage } from './pages/theme';
import type { ThemeConfig } from './theme-model';
import { TenantsPage, type TenantList } from './pages/tenants';
import { useDraft } from './draft';
import { PAGES, route, type Where } from './routes';
import { ScreensPage } from './screens/page';
import { TerminologyPage } from './screens/terminology';
import { FIXTURES, useResource, type Loaded, type Resource } from './source';
import './styles.css';

// The token first: a sign-in hands it over in the fragment, which the hash router would otherwise read as a route.
const token = takeToken(window);
const sel = readSelection(location.search);
const t = strings(sel.locale);
document.documentElement.lang = sel.locale;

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
      </section>
    </main>
  );
}

function Console({ token }: { token: string }) {
  const where = useWhere();
  const [open, setOpen] = useState(false);
  const agency = where.console === 'agency' ? where.agency : '';
  // the agency list is the platform team's: an agency's own console never asks for it
  const list = useResource<TenantList>('tenants', token, '', '', where.console === 'platform' || (where.console === 'agency' && where.operator));
  const name = (list.state === 'ok' && list.data.items.find((r) => r.id === agency)?.name) || agency;
  useEffect(() => setOpen(false), [where]);
  const draft = useDraft(agency);

  const page = PAGES.find((p) => p.console === where.console && p.id === where.page) ?? PAGES[0];
  const title = where.console === 'platform' ? t('console.platform') : where.operator ? name : t('console.agency');
  return (
    <div className={`layout ${where.console}`}>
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
        <Tabs where={where} t={t} />
        <h1>{t(page.label)}</h1>
        {where.console === 'agency' && where.page === 'screens' ? (
          <ScreensPage token={token} tenant={agency} locale={sel.locale} />
        ) : where.console === 'agency' && where.page === 'terminology' ? (
          <TerminologyPage token={token} tenant={agency} locale={sel.locale} />
        ) : where.console === 'agency' && where.page === 'home' ? (
          <Overview tenants={where.operator ? list : undefined} tenant={agency} draft={draft} />
        ) : (
          <PageBody page={page.resource} endpoint={page.endpoint} list={list} tenant={agency} draft={draft} />
        )}
      </main>
    </div>
  );
}

function PageBody({ page, endpoint, list, tenant, draft }: {
  page: Resource | undefined;
  endpoint: string | undefined;
  list: Loaded<TenantList>;
  tenant: string;
  draft: ReturnType<typeof useDraft>;
}) {
  if (page === 'tenants') return <TenantsPage v={list} t={t} locale={sel.locale} />;
  if (page === 'settings') return <Settings tenant={tenant} draft={draft} />;
  if (page === 'theme') return <Theme tenant={tenant} draft={draft} />;
  if (page === 'modules') return <Modules tenant={tenant} draft={draft} />;
  if (page === 'messages') return <Messages tenant={tenant} draft={draft} />;
  if (page === 'versions') return <Publish tenant={tenant} draft={draft} />;
  return <NotConnected t={t} endpoint={endpoint} />;
}

function Settings({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const v = useResource<Explain>('settings', token, tenant, sel.locale);
  return <SettingsPage v={v} t={t} tenant={tenant} locale={sel.locale} edit={draft} />;
}

function Theme({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const v = useResource<ThemeConfig>('theme', token, tenant);
  return <ThemePage v={v} t={t} tenant={tenant} locale={sel.locale} edit={draft} />;
}

function Modules({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const v = useResource<ModulesConfig>('modules', token, tenant);
  return <ModulesPage v={v} t={t} edit={draft} />;
}

function Messages({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const v = useResource<MessagesConfig>('messages', token, tenant);
  return <MessagesPage v={v} t={t} edit={draft} />;
}

function Overview({ tenants, tenant, draft }: { tenants: Loaded<TenantList> | undefined; tenant: string; draft: ReturnType<typeof useDraft> }) {
  const settings = useResource<Explain>('settings', token, tenant, sel.locale);
  const modules = useResource<ModulesConfig>('modules', token, tenant);
  const messages = useResource<MessagesConfig>('messages', token, tenant);
  const versions = useResource<Versions>('versions', token, tenant);
  const s = useMemo(() => ({ tenants, settings, modules, messages, versions }), [tenants, settings, modules, messages, versions]);
  return <OverviewPage s={s} t={t} tenant={tenant} locale={sel.locale} edit={draft} />;
}

function Publish({ tenant, draft }: { tenant: string; draft: ReturnType<typeof useDraft> }) {
  const v = useResource<Versions>('versions', token, tenant);
  const settings = useResource<Explain>('settings', token, tenant, sel.locale);
  const theme = useResource<ThemeConfig>('theme', token, tenant);
  const modules = useResource<ModulesConfig>('modules', token, tenant);
  const messages = useResource<MessagesConfig>('messages', token, tenant);
  const sources = useMemo(() => ({ settings, theme, modules, messages }), [settings, theme, modules, messages]);
  return <PublishPage v={v} sources={sources} t={t} tenant={tenant} locale={sel.locale} edit={draft} />;
}

createRoot(document.getElementById('root')!).render(<StrictMode>{token ? <Console token={token} /> : <SignedOut />}</StrictMode>);
