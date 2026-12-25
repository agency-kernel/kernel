# Findings: kconn/sms-1

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-sms-twilio part 1: the gate, the numbers and a simulator (`crates/adapter-channels/src/sms/`). Mutations in
`tests/mutations.d/adapter-sms.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| sms-1 | "Any valid number" would let a typing mistake, or someone who fills in a form, make the agency pay for premium and foreign numbers | An agency lists the starts of the numbers it sends to; an empty list sends nothing | `only_the_prefixes_the_agency_allows`; mutation `sms-allowed-prefixes` | 010 | enforced |
| sms-2 | A provider that cannot be asked is easily read as "it never got the message", and the message is then sent twice | Not knowing is its own answer: only a provider that answers may say a message never arrived | `each_answer_of_a_provider`; mutation `sms-lookup-unknown` | 010 | enforced |
| sms-5 | The SMS text was looked up by the template's key, which in the tests was also the key of its default text: a guardian would have read the child's text, and every date was raw | The text of a message is its variant's; test every template of the pack, in every variant and language | `every_template_of_the_pack_reads_whole`, `a_guardian_reads_the_guardians_text_with_its_date_written_out`; mutations `sms-variant-text`, `sms-date-written` | 010 | enforced |
| sms-6 | The sign-up code does not go through the outbox, so it left over a connection still in `testing`, to anyone; no live adapter had been behind that path before | A rule on who may get a message holds on every path to an adapter: `send_now` reads the channel's connection as `deliver` does | `a_code_leaves_over_a_proven_connection_only`; mutations `sms-code-connection`, `sms-code-connection-off` | 037 | enforced |
| sms-7 | A national number with no country set (the default) was read as another country's; a prefix without its `+` was accepted and refused every SMS later | Refuse what would be guessed. A setting that can only be written one way has a format, checked when it is set | `a_national_number_needs_the_agencys_country`, `a_number_setting_has_its_format`; mutations `sms-national-without-country`, `sms-prefix-format` | 010, 024 | enforced |
