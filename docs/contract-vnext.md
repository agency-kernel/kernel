# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- The HubSpot email adapter (`crates/adapter-email-hubspot`, c-email-hubspot), not on offer. New secret key
  `email.hubspot_token`, new config key `email.provider_templates` (`message=template` pairs, the messages of the pack)
  and new delivery reason code `email.no_template` (409).

## Who must follow

Nobody has to.
