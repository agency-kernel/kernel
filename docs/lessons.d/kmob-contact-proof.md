# Lessons from kmob/contact-proof

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-36 | The kernel proves a contact with a code (k-contact-unique), but no screen asked for one: a person could not check their own email or phone, and the proof's column was a pack field the UI would have had to name. | A block that shows a kernel proof reads its column from the blueprint (`unique_contacts.proven`), given by the compiler, never named by a page; it is validated to read one record and that column. A send counts against the kernel's hourly sends, so it is never retried and waits before the next one, a refusal's own wait first (`edge.rate_limited`'s `retry_after`). It offers a code on the reader's own record only (the row's `self_update` flag): elsewhere the kernel refuses it, so the block shows the state and nothing to press. A partial code is never sent (each refused try counts). | test/unit/contact-proof.test.ts, test/e2e/contact-proof.spec.ts; mutations kmob-contact-* | checked |
