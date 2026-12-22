# Findings: kgap/resp-1

Same columns as [lessons.md](../lessons.md). Lane K-GAP, G-RESP-1 (UI parity audit 22 Dec).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-resp-1-1 | The one-row top bar (G-PCC-PW6) was made by forbidding the bar to wrap: with a full bar (switches, search, bell, sign-out, three quick actions) a 1000 px window scrolled sideways by 113 px, the last controls off-screen | Keep a bar on one row by what the title counts toward the fit (a small minimum width), never by forbidding the wrap: what does not fit beside the minimum goes to a next row | e2e topbar-one-row.spec.ts, G-RESP-1 at 768, 1000 and 1199 px: no sideways scroll, every control inside the bar, one row where it fits | 012 | enforced |
