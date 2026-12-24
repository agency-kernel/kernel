# Lessons from boui/console-draft-publish (bo-console-e2e part 2b: publish and restore through the server)

| # | Rule | Check | Status |
|---|---|---|---|
| boui-31 | A write made of several calls (here: save the draft without the left-out changes, publish, save them back) puts back what it took when a later call fails. When only the last call fails, the page says what is done and what was lost, not "failed". | `draft-server.spec.ts` "a refused publish puts the whole draft back", "published but the changes left out could not be kept" | new |
| boui-33 | One write at a time per agency, in the hook and on the button: the button goes off while it runs, and the hook drops a second call made before the page draws again (two clicks in one task). Either alone looked enough; each has its own test. | `draft-server.spec.ts` "while a publish runs its button is off", "two clicks in the same moment publish once" | new |
