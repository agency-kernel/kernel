# 050. Signed commitments: a row per signature, never changed

- **Status:** proposed
- **Date:** 2026-12-28

## Context

An agency asks each person who joins (a tutor, a guardian) to read and sign its commitments, with their initials and,
when they sign at a site, the place and whether they give image rights. The signed copy must never change: a person
who signs again after a renewal or a profile change signs a new copy, and the first one stays. Until now the person
record had a date, `contract_signed_on`, and nothing wrote it (f-onboarding-docs-contract).

## Decision

1. **A `sign` step kind** in `onboarding.yaml` (ADR 032). It is by the person alone (`by: [subject]`, checked at
   load) and names where its signatures go: `sign: { entity, record, version, in_person }`.
2. **Each signature is a row of its own** on the step's entity (`commitment_signature` in the tutoring pack), of the signature shape (`person_id`, `commitments_version`,
   `initials`, `place`, `image_rights`, `signed_on`) with a `ref` to the person's record. The loader refuses a
   signature entity that something can change: a create that is not a module's alone, any update field, a command or
   a lifecycle. Signing again is a new row.
3. **The module checks who signs**, before any write: the person themself, acting as themself (staff, another
   guardian and a guardian acting for a child are refused `onboarding.subject_only`), on an open step, with initials of
   1 to 4 letters; in person a place is required and image rights may be given, otherwise neither is sent. The row
   and the step's date are written as the person in one unit of work (`Records::batch`): the person's own create on
   the signature entity and their own step command (`module_fields`), so neither is ever written without the other.
4. **The version** of the commitments is an agency setting, `onboarding.commitments_version`, written on each row
   (until part 4 replaces it, below).
5. **Erasing a person** (ADR 048) clears the initials and the place; the row stays to say that a version was signed.

## Parts

1. A file written once (`kmod/file-once`, landed): the field a signed copy is kept in.
2. Signing, in two stacked branches, each reviewed on its own delta:
   a. the signature entity, its access and its table (`kmod/onboarding-sign-entity`);
   b. the `sign` step kind, its load checks, the `contract` step of each journey, the module's checks, the route and
      the row written with the step's date (`kmod/onboarding-sign`). The step kind cannot land alone: its version
      key needs a consumer that reads it, and only the signing code does.
3. The signed PDF copy, built on the setting `onboarding.commitments_version` as it is (`kmod/onboarding-sign-pdf`).
4. The commitments text as a versioned content entry, one per agency. A change of wording is a new version that
   asks people again, and old versions and who accepted which are kept. The text goes into the PDF, the setting goes,
   and staff can reopen a step, with signing again when the version goes up.
5. The documents step.

## Consequences

- Staff read the signatures in their scope (the person's site, copied from their record at create); nobody edits one.
- A journey signed in person sends the place; the in-person tutor's journey is the one declared so today.
