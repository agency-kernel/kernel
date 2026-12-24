# Findings: lane K-MOB, kmob/bundle-3

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-10 | kmob/bundle-3 (k-signup-screen, kmob #116): under the identity provider's sign-in the server takes the agency from `X-Tenant`, a UUID (`auth.tenant_missing` without it); the app's records API never sent it, and its tenant is the UI fixture's slug, which the kernel does not know. Every call of a person signed in at the provider was refused; the demo and the end-to-end runs never saw it, because a dev token carries its tenant | A tenant file names the agency's kernel id (`kernel_tenant`, a UUID, optional); the compiler puts it in the tenant's data file and every records call sends it as `X-Tenant`: lists, the meta, the CSV export and the people directory. One per tenant file, so nothing chooses an agency for the person | `spikes/s4-ui/test/unit/kernel-tenant.test.ts` (each kind of call; none without the id; a slug refused); `test/unit/app.test.ts` (a product and a full build of a fixture copy that names an id carry it in the data file); mutations kmob-x-tenant-header, kmob-x-tenant-directory, kmob-x-tenant-product-data, kmob-x-tenant-full-data | - | enforced |
