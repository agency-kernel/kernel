import { StrictMode, useEffect, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { readSelection, signOut, takeToken } from '@s4/runtime/host';
import { strings } from './i18n';
import { Nav, type TenantChoice } from './nav';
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
import { PAGES, parseHash, type Where } from './routes';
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
  const [w, setW] = useState(() => parseHash(location.hash));
  useEffect(() => {
    const on = () => setW(parseHash(location.hash));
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
  const list = useResource<TenantList>('tenants', token);
  // The chosen tenant: the route's, else the one the sign-in named (`?tenant=`). Choices are the tenant list when it
  // is connected; the chosen tenant is always one, by id, when the list does not name it (never an invented name).
  const tenant = where.group === 'tenant' ? where.tenant : sel.tenant;
  const choices: TenantChoice[] = list.state === 'ok' ? list.data.items.map((r) => ({ id: r.id, name: r.name })) : [];
  if (tenant && !choices.some((c) => c.id === tenant)) choices.unshift({ id: tenant, name: tenant });
  useEffect(() => setOpen(false), [where]);
  const draft = useDraft(tenant);

  const page = PAGES.find((p) => p.group === where.group && p.id === where.page) ?? PAGES[0];
  return (
    <div className="layout">
      <header className="brand">
        <span className="logo" aria-hidden="true" />
        <span className="name">{t('nav.title')}</span>
        <button type="button" className="menu" aria-expanded={open} aria-controls="console-nav" onClick={() => setOpen(!open)}>
          ☰<span className="sr-only">{t('nav.label')}</span>
        </button>
      </header>
      <Nav where={where} tenant={tenant} tenants={choices} t={t} open={open} onSignOut={() => signOut(window)} />
      <main className="content">
        {FIXTURES && (
          <p className="fixture-banner" role="note">
            {t('fixture.banner')}
          </p>
        )}
        <h1>{t(page.label)}</h1>
        {where.group === 'tenant' && where.page === 'screens' ? (
          <ScreensPage token={token} tenant={tenant} locale={sel.locale} />
        ) : where.group === 'tenant' && where.page === 'terminology' ? (
          <TerminologyPage token={token} tenant={tenant} locale={sel.locale} />
        ) : where.group === 'tenant' && where.page === 'overview' ? (
          <Overview tenants={list} tenant={tenant} draft={draft} />
        ) : (
          <PageBody page={page.resource} endpoint={page.endpoint} list={list} tenant={tenant} draft={draft} />
        )}
      </main>
    </div>
  );
}

function PageBody({ page, endpoint, list, tenant, draft }: {
  page: Resource | undefined;
  endpoint: string;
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

function Overview({ tenants, tenant, draft }: { tenants: Loaded<TenantList>; tenant: string; draft: ReturnType<typeof useDraft> }) {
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
