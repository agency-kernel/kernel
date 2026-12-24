# Findings: lane K-MOB, kmob/signup-terms-url

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmob-13 | k-signup-screen part A (rev6 kmob #142): the sign-up form sent the agency's terms version, and the kernel stamped a consent the person never gave. The platform knew the version only: there was no text and no link to it anywhere | An agency's terms text has an address, `identity.terms_url` (a new key type, `https_url`: an absolute https link with a host, or empty; tenant only). `GET /v1/sign-up` answers it as `terms_url` (`null` while empty) beside the version. A version without an address takes no request (`identity.signup_terms_unpublished`, 409), so a client that shows no link cannot file a consent either (kmob #147) | `crates/kernel/src/tests/signup.rs` `an_agency_whose_terms_text_has_no_address_takes_no_request`; `crates/server/tests/signin.rs` `the_sign_up_screen_reads_the_terms_version_and_the_callers_own_open_request`; `crates/manifest/src/tests.rs` `an_https_url_key_takes_an_https_link_or_none`; mutations kmob-terms-url-refused, -refused-server, -read, -https | - | enforced |
