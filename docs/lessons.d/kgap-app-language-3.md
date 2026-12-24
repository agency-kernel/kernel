# Findings: kgap/app-language-3

Same columns as [lessons.md](../lessons.md). Lane K-GAP, f-app-language part 3 (web; the mobile app follows).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-app-language-3 | The agency's languages were readable (`GET /v1/languages`), but the web app still showed only the address's `locale`: no choice in the app, and a link without one opened in English whatever the browser said. | The app's language is settled among the offered ones only, in one order: the address, the person's choice kept on the device, the browser's languages, the agency's default. With none offered the address stands, as before; so it does where the browser refuses storage (a reload would sign the person out). The choice is a radio item of the user menu, each language by its own name. | `test/unit/app-language.test.ts`; `test/e2e/app-language.spec.ts` (with the blocked-storage cases) | 024 | enforced |
