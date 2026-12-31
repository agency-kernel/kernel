// First, before any schema is defined: the app's page allows no eval (crates/server/src/ui.rs).
import './no-eval.ts';
import { StrictMode, useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { ClientManifest, DocNavItem } from '@s4/schema';
import { hashLocation, isSignedOut, keepWayBack, readSelection, signedOutAddress, signInAgainAddress, signOut, takeToken, toHash, useAppLanguages, useMore, useReports, useScreenHost, WAY_BACK_KEY, wayBackRoles } from '@s4/runtime/host';
import { fetchRetrying, languageName, listenForCrashes, openingHeader, principalOf, shellText } from '@s4/runtime';
import { webRegistry } from './registry.tsx';
import { Icon, IconSetProvider } from './icons.tsx';
import { Toasts } from './shell/toasts.tsx';
import { Search } from './shell/search.tsx';
import { UserMenu, type MenuItem } from './shell/user-menu.tsx';
import { canReload, chooseIn, settleLanguage } from './shell/language.ts';
import { Bell } from './shell/bell.tsx';
import { HelpOpener, HelpPanel, useHelpOpener } from './shell/help.tsx';
import { badgeAtEnd, badgeName, useNavBadge, type BadgeApi } from './shell/nav-badge.ts';
import { useBrand } from './shell/brand-host.tsx';
import { logoFor } from './shell/brand.ts';
import { Popups } from './blocks/popup/web.tsx';
import { ModeSwitch } from './blocks/mode-switch/web.tsx';
import { groupOpen, onPage, toggleGroup, type GroupChoices } from './shell/groups.ts';
import { chosenScheme, flipScheme, isDark, keptScheme, SCHEME_KEY, schemeAtOpening, unsentKey } from './shell/scheme.ts';
import type { RecordsApi } from '@s4/runtime';
import { deviceStore, installApp, SELECTION_KEY, selectionSearch } from './install.ts';
import { loadSettings, signInFirst } from './signin.ts';
import { CallDock, showDockFrame } from './blocks/video-call/dock.tsx';
import { fieldText } from './records-blocks.tsx';
import { SignedOut } from './shell/signed-out.tsx';
import { Offline } from './shell/offline.tsx';
import { UpdateNeeded, UpdateSoon, useWebDeploy, withDeploy } from './shell/deploy.tsx';
import { GuestPage } from './blocks/video-call/guest-page.tsx';
import { isGuestAddress } from './blocks/video-call/guest.ts';
import './styles.css';

// Read at start (below), after the browser sign-in (signin.ts), which may hand the token over and restore the address
// the app was opened at. The token first: it may come in the fragment, which the hash router would otherwise read as
// a route; the selection from the address, or the one kept on the device for a launch from the home screen
// (f-phone-app, install.ts).
let sel: ReturnType<typeof readSelection> & { token?: string };
let location_: ReturnType<typeof hashLocation>;
// f-app-language: the language the address (or the kept selection) asks for, if any
let asked: string | undefined;
function readStart(links: boolean) {
  const search = selectionSearch(location.search, deviceStore);
  asked = new URLSearchParams(search).get('locale') ?? undefined;
  sel = { ...readSelection(search), token: takeToken(window, { links }) };
  // k-deploy-refresh: a page change loads the version deployed once there is another
  location_ = withDeploy(hashLocation('page.home'));
}

const NO_API: BadgeApi = { query: () => Promise.resolve({ error: 'none' }) };

function NavLink({ it, current, iconOnly = false, atEnd = false, api, strings, tick }: { it: DocNavItem; current: string; iconOnly?: boolean; atEnd?: boolean; api?: BadgeApi; strings?: Record<string, string>; tick?: unknown }) {
  // G-PCL-2: the item's count on its icon, like the bell's; the name says it ("Tasks, 3")
  const badge = useNavBadge(api ?? NO_API, it.badge, tick);
  // G-UX-6: the item's registry icon, in the theme's icon set and the link's text colour (unknown: nothing)
  const icon = (
    <span aria-hidden="true" className="ico" data-nav-icon={it.icon}>
      <Icon name={it.icon} />
      {badge && !atEnd && <span className="nav-badge">{badge}</span>}
    </span>
  );
  // G-PCL-12: in a sidebar the count is a pill at the end of the row
  const end = badge && atEnd ? <span aria-hidden="true" className="nav-badge nav-badge-end">{badge}</span> : null;
  // G-PCL-2: icon-only tabs keep the label as the link's accessible name; a count joins the name either way
  const name = iconOnly || badge ? badgeName(it.label, badge, strings?.['shell.nav.badge']) : undefined;
  const text = iconOnly ? null : <span>{it.label}</span>;
  const openHelp = useHelpOpener();
  // a help item opens the shell's help panel; a modified click (new tab or window) and a client without the panel
  // follow its link
  if (it.help && it.href && openHelp)
    return (
      <a className="nav-link" href={it.href} aria-haspopup="dialog" aria-label={name} onClick={(e) => {
          if (e.metaKey || e.ctrlKey || e.shiftKey) return;
          e.preventDefault();
          openHelp();
        }}>
        {icon}
        {text}
        {end}
      </a>
    );
  if (it.href)
    return (
      <a className="nav-link" href={it.href} target="_blank" rel="noopener noreferrer" aria-label={name}>
        {icon}
        {text}
        {end}
      </a>
    );
  const args = Object.fromEntries(Object.entries(it.args ?? {}).map(([k, v]) => [k, v.replace(/^"|"$/g, '')]));
  return (
    <a className="nav-link" href={toHash(it.route!, args)} aria-current={current === it.route ? 'page' : undefined} aria-label={name}>
      {icon}
      {text}
      {end}
    </a>
  );
}

/** The device's stored value, or null where storage is blocked (private mode, previews). */
function stored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}
function keep(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // storage blocked: the choice lasts this visit only
  }
}
function forget(key: string) {
  try {
    window.localStorage.removeItem(key);
  } catch {
    // storage blocked: nothing was kept
  }
}

function App({ manifest }: { manifest: ClientManifest }) {
  const [width, setWidth] = useState(window.innerWidth);
  useEffect(() => {
    const on = () => setWidth(window.innerWidth);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  const registry = useMemo(() => webRegistry(manifest.blocks), [manifest]);
  // the reader's light/dark choice (kept on the device); the address's scheme wins
  const [scheme, setScheme] = useState<string | undefined>(() => chosenScheme(sel.scheme, stored(SCHEME_KEY)));
  const selNow = useMemo(() => ({ ...sel, scheme }), [scheme]);
  const st = useScreenHost({ base: '.', sel: selNow, width, registry, home: 'page.home', location: location_, openLink: (h) => window.open(h, '_blank', 'noopener') });
  // k-user-prefs: where the server keeps the person's preferences (the records API), their light/dark choice follows
  // them to this device: read once the app is open, unless the address sets the scheme; kept on the device too
  const records = st.status === 'ready' && st.ctx.api.kind === 'records' ? (st.ctx.api as RecordsApi) : null;
  // a press of the switch in this visit: the read's answer, however late, never undoes it
  const chose = useRef(false);
  // sends a choice: marked for this person before the write (a closed page or a failed write leaves it, sent again at
  // their next opening), and cleared once the server keeps it, unless a later press has marked another since
  const mark = unsentKey(sel.tenant, principalOf(sel.token, sel.roles));
  const sendScheme = (api: RecordsApi, s: string) => {
    keep(mark, s);
    return api.setPrefs({ scheme: s }).then((ok) => {
      if (ok && stored(mark) === s) forget(mark);
    });
  };
  useEffect(() => {
    if (!records || sel.scheme) return;
    let live = true;
    void records.prefs().then((p) => {
      if (!live || chose.current) return;
      const at = schemeAtOpening(stored(mark), keptScheme(p));
      if (!at.show) return;
      keep(SCHEME_KEY, at.show);
      setScheme(at.show);
      if (at.send) void sendScheme(records, at.send);
    });
    return () => {
      live = false;
    };
  }, [records]);
  // k-deploy-refresh: the version deployed and the platform's oldest
  const deploy = useWebDeploy(records, manifest);
  // the brand's logo, favicon and web fonts for the scheme shown (none when the tenant ships no assets)
  const brand = useBrand(sel.tenant, st.status === 'ready' ? st.theme['mode.scheme'] : undefined);
  const [moreOpen, setMoreOpen] = useMore(st.status === 'ready' && 'nav' in st.doc ? st.doc.page : '');
  // f-app-language: the agency's languages, the one shown settled among them once read
  const langs = useAppLanguages(st.status === 'ready' ? (st.ctx.api as any) : undefined);
  // k-client-diagnostics: what breaks is reported to our own server, naming the page shown, never the person
  useReports(st.status === 'ready' ? (st.ctx.api as any) : undefined, { client: 'web', app_version: manifest.app_version, platform: 'web' }, st.status === 'ready' ? st.doc.page : undefined);
  useEffect(() => {
    if (langs) settleLanguage(window, langs, asked, sel.locale);
  }, [langs]);
  // G-PCM2-MENU: the user menu's search item opens the search dialog through this
  const searchOpener = useRef<(() => void) | null>(null);
  const [helpOpen, setHelpOpen] = useState(false);
  const [groupChoices, setGroupChoices] = useState<GroupChoices>({});
  // a new page opens the group that holds it (the reader's earlier choice for that group is forgotten)
  const shown = st.status === 'ready' && 'nav' in st.doc ? st.doc : null;
  const page = shown ? (shown.route === 'page.home' ? shown.page : shown.route) : '';
  useEffect(() => {
    if (shown) setGroupChoices((c) => onPage(c, shown.nav.items, page));
  }, [page]); // eslint-disable-line react-hooks/exhaustive-deps

  // G-UX-1, G37: the shell's own states before a document is there: a visible loading state, and an error that says
  // so in the reader's language (never the raw failure, kept in data-detail) with a retry.
  if (st.status === 'loading')
    return (
      <div className="app" data-state="loading" aria-busy="true">
        <div className="block-state" role="status">
          <span className="spinner" aria-hidden="true" />
          {shellText(sel.locale).loading}
        </div>
      </div>
    );
  if (st.status === 'error')
    return (
      <div className="app" data-state="error" data-detail={st.message}>
        <div className="block-state" data-state="error" role="alert">
          <span>{shellText(sel.locale).error}</span>
          <button type="button" className="btn" data-retry onClick={st.retry}>
            {shellText(sel.locale).retry}
          </button>
        </div>
      </div>
    );
  // p-access-closed-page: the server refused the person (their access is closed): the closed page, sign-out only
  if (st.status === 'access_closed') {
    const shownScheme = (scheme ?? (window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')) === 'dark' ? 'dark' : 'light';
    const leave = () => {
      deviceStore.remove(SELECTION_KEY);
      signOut(window, st.endSession, [], signedOutAddress(window.location.pathname, sel));
    };
    return <SignedOut tenant={sel.tenant} locale={sel.locale} scheme={shownScheme} leave={leave} />;
  }
  if (st.status === 'update')
    return (
      <div className="app update" data-state="ready" data-reason={st.doc.reason.code}>
        <main>
          <p role="alert">{st.doc.text}</p>
        </main>
      </div>
    );
  // k-deploy-refresh: too old, and nothing in progress any more (the banner told them first)
  if (deploy?.asking) return <UpdateNeeded locale={sel.locale} />;
  const { doc, theme, ctx } = st;
  const vars = Object.fromEntries(Object.entries(theme).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v]));
  const pattern = doc.nav.pattern;
  // the call dock (beside the app, so a page that fails or loads keeps the call) gets this page's tokens and pattern
  showDockFrame(vars, pattern, theme['mode.scheme']);
  const current = doc.route === 'page.home' ? doc.page : doc.route;
  const groups = doc.nav.groups;
  const footer = pattern === 'bottom-tabs' ? [] : doc.nav.items.filter((i) => i.place === 'footer');
  const ungrouped = doc.nav.items.filter((i) => i.place !== 'footer' && (!i.group || pattern === 'bottom-tabs'));
  const logo = logoFor(brand, pattern);
  // G-PCL-2: icon-only bottom tabs, when the navigation says so (the compiler sends it for bottom tabs only)
  const iconOnly = doc.nav.tab_labels === false;
  // G-PCM2-MENU: at the compact size the header's own controls fold into one user menu (a phone's title keeps its row)
  const flip = () => {
    const next = flipScheme(theme['mode.scheme']);
    keep(SCHEME_KEY, next);
    setScheme(next);
    chose.current = true;
    if (records) void sendScheme(records, next); // with the person, where the server keeps it
  };
  const signOutNow = () => {
    deviceStore.remove(SELECTION_KEY);
    // G-PCC-SIGNOUT: with no end-session URL, the app's own signed-out page, in the agency's look and language; the
    // tab keeps the way back to this app (tenant and roles) for its "Sign in again", never in the address
    keepWayBack(window.sessionStorage, sel);
    signOut(window, doc.nav.sign_out?.end_session, [], signedOutAddress(window.location.pathname, sel));
  };
  // G-PCC-PW10: a declared user menu holds the header's controls at every size, after its own pages (a profile); the
  // search stays an icon button in the bar, except at the compact size
  const um = doc.nav.user_menu;
  const compact = doc.key.size_class === 'compact';
  const unquote = (args: Record<string, string> = {}) => Object.fromEntries(Object.entries(args).map(([k, v]) => [k, v.replace(/^"|"$/g, '')]));
  const menu: MenuItem[] = [
    ...(um?.items ?? []).map((i, n) => ({ id: `page-${n}`, label: i.label, icon: i.icon ?? 'user', run: () => void (window.location.hash = toHash(i.route, unquote(i.args))) })),
    ...(doc.nav.search && compact ? [{ id: 'search', label: doc.strings['shell.search.open'] ?? 'shell.search.open', icon: 'search', run: () => searchOpener.current?.() }] : []),
    ...(doc.nav.scheme_switch ? [{ id: 'scheme', label: doc.strings['shell.scheme.dark'] ?? 'shell.scheme.dark', icon: 'moon', checked: isDark(theme['mode.scheme']), run: flip }] : []),
    // f-app-language: with a user menu and two languages or more, each one by its own name, the shown one checked
    ...(um && langs && langs.offered.length > 1 && canReload(window)
      ? langs.offered.map((l) => ({ id: `lang-${l}`, label: languageName(l), icon: 'chat', lang: l, radio: true, checked: l === sel.locale, run: () => chooseIn(window, l, sel.locale, doc.strings['shell.language.leave_form'] ?? 'shell.language.leave_form') }))
      : []),
    ...(doc.nav.sign_out ? [{ id: 'sign-out', label: doc.strings['shell.sign_out'] ?? 'shell.sign_out', icon: 'log-out', run: signOutNow }] : []),
  ];
  // ds-nav: with the shell's controls in the side menu the title comes first on every page; a phone keeps its bar
  const atSide = theme['layout.controls'] === 'side' && pattern !== 'bottom-tabs';
  const bare = menu.length === 0 && !doc.nav.mode_switch && !doc.nav.search && !doc.nav.bell && !(doc.nav.quick_actions ?? []).length;
  const fold = doc.key.size_class === 'compact' && menu.length > 0;
  const folded = fold || (um !== undefined && menu.length > 0);
  const qa = doc.nav.quick_actions;
  const quickActions = pattern !== 'bottom-tabs' && qa.length > 0 && (
    <div className="row-actions">
      {qa.map((a, i) => (
        <button key={i} type="button" className="btn primary" onClick={() => ctx.run(a)}>
          {a.kind === 'command' ? a.label : ''}
        </button>
      ))}
    </div>
  );
  const controls = (
    <>
      {doc.nav.mode_switch && <ModeSwitch node={{ id: 'shell-mode-switch', props: doc.nav.mode_switch }} ctx={ctx} />}
      {doc.nav.scheme_switch && !folded && (
        <button
          type="button"
          role="switch"
          className="btn scheme-switch"
          aria-checked={isDark(theme['mode.scheme'])}
          onClick={flip}
        >
          {doc.strings['shell.scheme.dark'] ?? 'shell.scheme.dark'}
        </button>
      )}
      {doc.nav.search && <Search items={[...doc.nav.items, ...doc.nav.more]} sources={doc.nav.search.sources} api={ctx.api as any} say={(m, f, v) => fieldText(ctx, m, f, v)} strings={doc.strings} trigger={!fold} icon={um !== undefined} opener={searchOpener} />}
      {doc.nav.bell && <Bell bell={doc.nav.bell} api={ctx.api as any} strings={doc.strings} tick={`${ctx.tick}:${doc.page}`} locale={ctx.locale} />}
      {/* G105: sign out of this tab, then the identity provider's end-session page (or the start page); with a
          declared user menu (G-PCC-PW10) it is in the menu at every size */}
      {doc.nav.sign_out && !fold && (
        !folded && (
          <button type="button" className="btn sign-out" onClick={signOutNow}>
            {doc.strings['shell.sign_out'] ?? 'shell.sign_out'}
          </button>
        )
      )}
      {folded && <UserMenu label={doc.strings['shell.user_menu'] ?? 'shell.user_menu'} items={menu} nameFrom={um?.name_from} role={um?.role} compact={doc.key.size_class === 'compact'} api={ctx.api as any} tick={`${ctx.tick}:${doc.page}`} />}
    </>
  );
  const entries = (
    <>
      <ul>
        {ungrouped.map((it) => (
          <li key={it.id}>
            <NavLink it={it} current={current} atEnd={badgeAtEnd(pattern)} iconOnly={iconOnly} api={ctx.api as any} strings={doc.strings} tick={`${ctx.tick}:${doc.page}`} />
          </li>
        ))}
        {doc.nav.more.length > 0 && (
          <li>
            <button type="button" className="nav-link" aria-expanded={moreOpen} onClick={() => setMoreOpen(!moreOpen)} aria-label={iconOnly ? doc.strings['runtime.more'] : undefined}>
              <span aria-hidden="true" className="ico" data-nav-icon="more-horizontal">
                <Icon name="more-horizontal" />
              </span>
              {!iconOnly && <span>{doc.strings['runtime.more']}</span>}
            </button>
          </li>
        )}
      </ul>
      {pattern !== 'bottom-tabs' &&
        groups
          .filter((g) => doc.nav.items.some((i) => i.group === g.id && i.place !== 'footer'))
          .map((g) => (
            <div key={g.id} role="group" aria-label={g.label} className="nav-group">
              <button
                type="button"
                className="nav-group-label"
                aria-expanded={groupOpen(g, doc.nav.items, current, groupChoices)}
                aria-controls={`nav-group-${g.id}`}
                onClick={() => setGroupChoices((c) => toggleGroup(c, g, doc.nav.items, current))}
              >
                <span className="nav-group-name">
                  {g.icon ? <Icon name={g.icon} /> : null}
                  <span>{g.label}</span>
                </span>
                <span aria-hidden="true" className="nav-group-chevron" />
              </button>
              <ul id={`nav-group-${g.id}`} hidden={!groupOpen(g, doc.nav.items, current, groupChoices)}>
                {doc.nav.items
                  .filter((i) => i.group === g.id && i.place !== 'footer')
                  .map((it) => (
                    <li key={it.id}>
                      <NavLink it={it} current={current} atEnd={badgeAtEnd(pattern)} api={ctx.api as any} strings={doc.strings} tick={`${ctx.tick}:${doc.page}`} />
                    </li>
                  ))}
              </ul>
            </div>
          ))}
      {footer.length > 0 && (
        <ul className="nav-footer">
          {footer.map((it) => (
            <li key={it.id}>
              <NavLink it={it} current={current} atEnd={badgeAtEnd(pattern)} api={ctx.api as any} strings={doc.strings} tick={`${ctx.tick}:${doc.page}`} />
            </li>
          ))}
        </ul>
      )}
      {moreOpen && (
        <ul className="more">
          {doc.nav.more.map((it) => (
            <li key={it.id}>
              <NavLink it={it} current={current} atEnd api={ctx.api as any} strings={doc.strings} tick={`${ctx.tick}:${doc.page}`} />
            </li>
          ))}
        </ul>
      )}
    </>
  );
  const nav = (
    <nav aria-label={doc.strings['runtime.main_nav'] ?? 'Main'} className={`nav nav-${pattern}${iconOnly ? ' nav-icons-only' : ''}`}>
      {logo && (
        <div className="brand-logo">
          <img src={logo} alt="" />
        </div>
      )}
      {atSide && quickActions}
      {atSide ? <div className="nav-entries">{entries}</div> : entries}
      {atSide && <div className="nav-controls">{controls}</div>}
    </nav>
  );
  // the tenant theme's icon set (`icons.set`) for every icon on the page
  return (
    <HelpOpener.Provider value={() => setHelpOpen(true)}>
    <IconSetProvider set={theme['icons.set']}>
    <div className="app" data-state="ready" data-scheme={theme["mode.scheme"]} data-pattern={pattern} data-controls={theme['layout.controls']} data-size={doc.key.size_class} data-page={doc.page} style={vars as any}>
      {pattern !== 'bottom-tabs' && nav}
      <div className="body">
        <header className="top" hidden={!!openingHeader(doc.root) && (atSide || (theme['layout.controls'] === 'side' && bare))}>
          {/* G-PCC-PW6: a long title gives way (ellipsis) so the bar stays one row; the pointer shows it whole */}
          {/* G-PCC-PW9: a page that opens with its own page-header@1 shows the title there, once (that header is the h1) */}
          {openingHeader(doc.root) ? <span className="top-fill" /> : <h1 title={doc.title}>{doc.title}</h1>}
          {!atSide && controls}
          {!atSide && quickActions}
        </header>
        <Popups ctx={ctx} signOut={doc.nav.sign_out && signOutNow} />
        <UpdateSoon state={deploy} locale={sel.locale} />
        <Offline text={doc.strings['runtime.offline'] ?? 'runtime.offline'} />
        <main>{ctx.render(doc.root)}</main>
        <Toasts message={st.toast} resultId={st.toastId} strings={doc.strings} />
      </div>
      {pattern === 'bottom-tabs' && qa.length > 0 && (
        <button type="button" className="fab" aria-label={qa[0].kind === 'command' ? qa[0].label : ''} onClick={() => ctx.run(qa[0])}>
          <span aria-hidden="true">＋</span>
        </button>
      )}
      {pattern === 'bottom-tabs' && nav}
      <HelpPanel api={ctx.api as any} mode={(ctx.scope.context as { mode?: string } | undefined)?.mode} strings={doc.strings} shown={helpOpen} onClose={() => setHelpOpen(false)} />
    </div>
    </IconSetProvider>
    </HelpOpener.Provider>
  );
}

// Relative to the page: the app is served at the site root (tests) or under /app/ by the server.
// G-PCC-SIGNOUT: the signed-out page instead of the app: after a sign-out (the address's mark, where no sign-in
// starts, or the provider's session would sign the person straight back in), with no tenant, or with no token where
// the server signs people in (a refused or failed sign-in).
let signedOut = false;
let provider = false;
// Row k-call-guests part 4: a guest's address (the mark `guest`) opens the guest's join page alone, before anything
// else: no sign-in, no settings, no clients file, no app, no crash reports. The page calls only the guest's join.
const guest = isGuestAddress(window.location.search);
if (guest) {
  const dark = window.matchMedia?.('(prefers-color-scheme: dark)').matches;
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <GuestPage search={window.location.search} hash={window.location.hash} scheme={dark ? 'dark' : 'light'} />
    </StrictMode>,
  );
  // another link pasted in the same tab changes only the part after #, which loads nothing: read it afresh
  window.addEventListener('hashchange', () => window.location.reload());
}
// what nobody caught, a render's crash outside the blocks among them (React reports those on the window; a block's own
// is reported by its safety net, registry `Safe`): from the start, so a crash while the app signs in or reads its
// clients file is kept and sent once the app has its API (runtime `diagnostics`); never on a guest's page
if (!guest) listenForCrashes(window);
if (!guest)
loadSettings(window)
  .then(async (settings) => {
    const marked = isSignedOut(window.location.search);
    const boot = marked ? ({ kind: 'ready' } as const) : await signInFirst(window, settings.signIn, settings.tokenLinks);
    if (boot.kind === 'leaving') return new Promise<never>(() => {}); // on the way to the provider: render nothing
    readStart(settings.tokenLinks);
    provider = !!settings.signIn;
    signedOut = marked || !sel.tenant || (provider && !sel.token);
    if (!signedOut) {
      try {
        window.sessionStorage.removeItem(WAY_BACK_KEY); // back in the app: the way back is spent
      } catch {
        // storage refused: nothing was kept
      }
    }
    // asked again after a 429 like every read (k-ui-refused-read-no-crash): this file decides whether the app starts
    return fetchRetrying('clients.json');
  })
  .then((r) => r.json())
  .then((clients: ClientManifest[]) => {
    if (signedOut) {
      document.documentElement.lang = sel.locale;
      // the reader's choice, else the device's (rev8 #134 NIT)
      const chosen = chosenScheme(sel.scheme, stored(SCHEME_KEY));
      const scheme = (chosen ?? (window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')) === 'dark' ? 'dark' : 'light';
      // a way back only where the server signs people in (rev8 #134): with sign-in links there is nothing to start
      const again = provider ? signInAgainAddress(window.location.pathname, window.location.search, wayBackRoles(window.sessionStorage, sel.tenant)) : undefined;
      createRoot(document.getElementById('root')!).render(
        <StrictMode>
          <SignedOut tenant={sel.tenant} locale={sel.locale} scheme={scheme} again={again} />
        </StrictMode>,
      );
      return;
    }
    const manifest = clients.find((c) => c.id === sel.client) ?? clients.find((c) => c.id === 'web-1')!;
    document.documentElement.lang = sel.locale;
    installApp(sel.tenant);
    createRoot(document.getElementById('root')!).render(
      <StrictMode>
        <App manifest={manifest} />
        {/* the tab's call under way: beside the app, never under a page or its loading and error states (k-call-shell) */}
        <CallDock tenant={sel.tenant} />
      </StrictMode>,
    );
  });
