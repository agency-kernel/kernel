# Contract vnext

Frozen by the merge queue from v77 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Self sign-up requests (f-self-signup, part 1 of 3). The tutoring pack gains the `signup` entity (table `signups`,
  core contract checked by the kernel at load): `requested` -> `approved` | `declined`, filed only by the kernel
  (`create.module_only`) for a sign-in subject in an agency that takes requests (new config `identity.self_signup`,
  off by default), one open request per subject (409 `identity.signup_pending`). Coordinators list and read the
  requests of their scope and decline them with the generic command route. New refusals: 403
  `identity.signup_email_unverified`, 409 `identity.signup_pending`, 409 `identity.signup_not_pending`. The routes that
  file and approve a request come in parts 2 and 3.

## Who must follow

Nobody. The entity is new; nothing existing changes.
