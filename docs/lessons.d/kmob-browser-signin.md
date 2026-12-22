# Findings: lane K-MOB, kmob/browser-signin-1

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-1 | kmob/browser-signin-1 (f-browser-signin): the served web app had no sign-in of its own; a token came only in a sign-in link's `#token=` fragment, with no proof that this tab asked for it (GA22) | A browser sign-in is the code flow with PKCE (S256) for a public client: the verifier and a random state are kept in the tab's sessionStorage, the answer is accepted only with this tab's state and used once, within a lifetime; the code is traded only for a bearer access token, without cookies, and the token stays in sessionStorage | `test/unit/signin.test.ts`; mutations `kmob-signin-state`, `kmob-signin-single-use`, `kmob-signin-lifetime` | 006 | enforced |
