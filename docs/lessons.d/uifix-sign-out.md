# Findings: uifix/sign-out

Same columns as [lessons.md](../lessons.md). G105: Sign out in the shell.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-so-1 | A signed-in tab kept its bearer token in sessionStorage until the tab closed, with no way to sign out: on a shared computer the next person used the same session | The shell offers Sign out when the navigation declares it (every client); it removes the token and the tab's selection before it leaves, so nothing signed in is left even if the next page never loads, then opens the identity provider's end-session URL, a link checked like any other (https on a `link_hosts` host, `ui.link.not_allowed`), or the app's start page. No kernel change: under ADR 006's interim the kernel holds no session to end | `spikes/s4-ui/test/unit/sign-out.test.ts`; `test/e2e/sign-out.spec.ts` (web and native: token gone, end-session page opened); `tests/mutations.d/ui-sign-out.yaml` | 006 | enforced |
