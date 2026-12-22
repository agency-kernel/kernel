# Findings: boui/console-ux-shells

Same columns as [lessons.md](../lessons.md). The console split into an agency console and a platform console (row bo-ux-shells).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-7 | The shared console asked for the platform's agency list on every page, an agency's own included, only to fill a switcher (the fixtures build loaded it; live it would have been a refused call) | A console asks only for what its audience may read: an agency's own console never calls a `/v1/platform/*` endpoint, even one it would hide; hiding is not access, the server still decides | consoles.spec.ts "agency console: never asks for the platform agency list" | | done |
