// G-PCC-SIGNOUT: the app's own signed-out page. A sign-out with no end-session URL lands here (signedOutAddress:
// the tenant, client and locale, never the roles nor the token), and so does an app opened with no tenant, or with no
// token where the server signs people in (a refused sign-in). It never asks for a screen document, so it never fails
// on a missing one.
// - The tenant known: its look (the theme's light or dark tokens, as the reader last chose, at the default density) and
//   its full logo, in the reader's language. Where the server signs people in, "Sign in again" (the same address
//   without the mark, with the roles the tab kept: the sign-in starts there and the person is back in the app); with
//   sign-in links only, a line to use the link again (rev8 #134).
// - No tenant: the shell's look and a line saying the address opens no app; no button, there is nowhere to go back to.
// - p-access-closed-page (`leave`): the same page for a person whose access is closed (the server refused them): a
//   line that says so and one button, Sign out; nothing of the app is drawn, so no data is asked for.
import { useEffect, useState } from 'react';
import { shellText } from '@s4/runtime';
import { useBrand } from './brand-host.tsx';

/** `again`: the address of "Sign in again", where the server signs people in; none with sign-in links (a line says so).
 *  `leave`: the access-closed page instead, its Sign out running this. */
export type SignedOutProps = { tenant: string; locale: string; scheme: 'light' | 'dark'; again?: string; leave?: () => void };

export function SignedOut({ tenant, locale, scheme, again, leave }: SignedOutProps) {
  const t = shellText(locale);
  const brand = useBrand(tenant || undefined, scheme);
  const [vars, setVars] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!tenant) return;
    let on = true;
    fetch(`./theme/${encodeURIComponent(tenant)}/${scheme}-comfortable.json`)
      .then((r) => (r.ok ? r.json() : null))
      .then(
        (j) => on && j && typeof j === 'object' && setVars(Object.fromEntries(Object.entries(j as Record<string, string>).map(([k, v]) => [`--${k.replace(/\./g, '-')}`, v]))),
        () => {},
      );
    return () => void (on = false);
  }, [tenant, scheme]);
  const logo = brand?.logo.full ?? brand?.logo.mark;
  if (leave)
    return (
      <div className="app" data-state="access-closed" data-scheme={scheme} style={vars as any}>
        <main className="signed-out">
          {logo ? <img className="signed-out-logo" src={logo} alt="" /> : null}
          <h1>{t.accessClosed}</h1>
          <button type="button" className="btn primary" data-sign-out onClick={leave}>
            {t.signOut}
          </button>
        </main>
      </div>
    );
  return (
    <div className="app" data-state="signed-out" data-scheme={scheme} style={vars as any}>
      <main className="signed-out">
        {logo ? <img className="signed-out-logo" src={logo} alt="" /> : null}
        <h1>{tenant ? t.signedOut : t.noApp}</h1>
        {tenant && again ? (
          <a className="btn primary" href={again}>
            {t.signInAgain}
          </a>
        ) : null}
        {tenant && !again ? <p>{t.byLink}</p> : null}
      </main>
    </div>
  );
}
