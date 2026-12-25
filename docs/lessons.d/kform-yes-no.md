# Findings: kform/form-yes-no

Same columns as [lessons.md](../lessons.md). Lane K-FORM.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kform-yes-no-1 | A records form drew a yes/no field as a text box, since no branch of its input named the type (G-PCW-20) | A form draws every declared field type with its own control; the box says "not set" for a value the form does not know (optional, or the server's default), never a "no" nobody chose | `form-yes-no.spec.ts` on web and native, `form-yes-no.test.ts`; mutations `kform-yes-no-*` | - | enforced |
| kform-yes-no-2 | A given value that was no yes/no ("TRUE") became "no" on a field the write must send, so nobody saw the mistake (review) | A client never replaces a value it cannot read: it sends it as given and the server refuses it at the field | `form-yes-no.test.ts`; mutation `kform-yes-no-given` | - | enforced |
| kform-yes-no-3 | In a browser, Space did nothing on the native checkboxes: react-native-web presses only buttons and menu items with it (review) | A native control with role checkbox or radio handles Space itself | `form-yes-no.spec.ts` (Space); mutation `kform-yes-no-space` | - | enforced |
