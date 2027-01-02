# Lessons from kds/push-register

Same columns as docs/lessons.md; folded in after the merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-pr-1 | A device taken away on the server only keeps its token where the phone had no network at sign-out | Signing out both removes the device and gives its token back to the platform | `test/unit/push-device.test.ts`, `test/e2e/push-device.spec.ts`; mutations `kds-pr-drop`, `kds-pr-forget`, `kds-pr-wired` | 045 | enforced |
| kds-pr-2 | A registration on its way at sign-out can land after the removal | What a sign-out removes is removed again after any write still on its way | `test/unit/push-device.test.ts`; mutation `kds-pr-late` | 045 | enforced |
| kds-pr-3 | An agency cannot remove a device from another one, so a page left without signing out keeps it there | A device last registered for another person or agency gives its token back before it is registered again | `test/unit/push-device.test.ts`; mutation `kds-pr-other` | 045 | enforced |
| kds-pr-4 | A page open to everyone (a sign-up) would have registered the device for nobody | A device is registered only for a person who is signed in | `test/e2e/push-device.spec.ts`; mutation `kds-pr-nobody` | 045 | enforced |
| kds-pr-5 | Signing out without network forgot whose token the device held before the token was given back: the next person, of another agency, was registered on it | What is undone over the network is marked as done only once it worked; the next start tries again, and nobody is registered before | `test/unit/push-device.test.ts` "THE TOKEN OF WHO SIGNED OUT OFFLINE SERVES THE NEXT PERSON"; mutations `kds-pr-mark`, `kds-pr-again`, `kds-pr-clear`, `kds-pr-wait` | 045 | enforced |
| kds-pr-6 | A token that came late was sent for a person no longer shown | What stops following somebody also stops what is still on its way for them | `test/unit/push-device.test.ts` "A LATE TOKEN IS SENT FOR WHO IS NO LONGER SHOWN"; mutation `kds-pr-stop` | 045 | enforced |
