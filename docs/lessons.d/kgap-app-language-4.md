# Findings: kgap/app-language-4

Same columns as [lessons.md](../lessons.md). Lane K-GAP, f-app-language part 4 (the phone app).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-app-language-4 | The phone app opened in the address's language or English, with no way to pick one; on a device no address exists, so it was always English. | The phone app settles its language as the web app does (runtime `chooseLanguage`, one order for both). The choice is a radio group in its header, shown at once with no reload; the language is settled once only, since a new language rebuilds the API and reads the languages again. Only a language the address names is asked for. Where it is kept is the platform's own file: localStorage under the web app's key in the web export (`language.web.ts`, declared in `native/web-only.json`), the app's life on a device until a storage package is chosen. | `test/e2e/app-language.spec.ts` (native cases, a records tenant, a French device); `test/unit/native-no-dom.test.ts`; mutations kgap-app-language-settle-once, kgap-app-language-native-asked | 024 | enforced (device: not kept across launches) |
