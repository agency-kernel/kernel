# Contract vnext

Frozen by the merge queue from v156 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- Email over a tenant's connection (c-email-smtp part 1):
  - A production tenant's emails go to its `email` connection; with none, a message is refused (`email.not_connected`)
    instead of kept for the test API. Other environments are as before. The only provider is `email-simulator`; its
    connection declares `sender_name` and `sender_address`, both required.
  - An email carries `Message.reply_to` as its reply address.
  - A pack may give a message a subject: the text `<key of the text>.subject`; else it is `message.email_subject`.
  - New secret key `email.simulator_key`; new delivery reason codes `email.not_connected`, `email.connection_changed`,
    `email.address_invalid`, `email.no_text`, `email.refused`, `email.message_refused`, `email.sender_refused`,
    `email.unavailable`.

## Who must follow

Nobody has to.
