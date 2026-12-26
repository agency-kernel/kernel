# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

  - Part 2: the Twilio adapter (`crates/adapter-sms-twilio`), tested on a local fake server only and not on offer: no
    deployment declares it yet. New secret key `sms.twilio_token`; new codes `sms.message_refused`, `sms.sender_refused`.

## Who must follow

Nobody has to.
