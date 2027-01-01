# 037. Provider connections: one port per tenant and kind, credentials in the secret stores, one conformance suite

- **Status:** proposed
- **Date:** 2026-12-22

## Context

ADR 034 gives a tenant a sealed place for its provider credentials. The connector rows (email, SMS, push, video,
calendars, CRM, training, content, AI; planning of 22 Dec) also need to know which provider a tenant uses for a
kind of work, its non-secret settings (a sender address, an SMTP host, a region), and whether that connection works.
Every adapter would otherwise read that from its own config keys, in its own shape, and test its own walls. Two
things do not fit ADR 034 as it stands. An inbound message (a webhook from a video, training or CRM provider) comes
from whichever providers the agency uses, several at once. A calendar is connected by each person with their own
account, so its token belongs to a person, not to the tenant. This is tier 1 (tenancy, identity, messaging): every
connector row waits on it.

## Decision

1. **A connection per tenant and kind.** A kernel internal table `tenant_connections` (ADR 003, forced RLS) holds
   one row per tenant and kind: `kind`, `provider`, `state`, `settings` (JSON), `version`, who changed it when, and
   the last failure's reason code.
   - **Kinds** are a closed list declared in the core pack (`packs/core/connections.yaml`): email, sms, push,
     video, calendar, crm, training, content, ai. kernel-api names no kind; a kind outside the list is refused at
     load and at write.
   - **Providers** are declared by their adapter: its kind, its id (for example `smtp` or `email-simulator`), the schema
     of its settings, the secret names it reads (registry keys `secret: true`, ADR 034 decision 3), and the hosts it
     calls. A provider belongs to exactly one kind: a provider id is unique across kinds (each kind has its own
     simulator), and a second declaration is refused at load. So at most one connection of a tenant names a
     provider, and a provider's secrets serve that one connection. A provider's settings are checked against its
     schema on every write. A setting is never a secret: a
     key declared secret is refused there (`settings.secret_key`, as in `PATCH /v1/settings`). The schema marks
     the settings that decide where a credential goes, or how it travels (a host, a port, an endpoint, a TLS or
     authentication mode: a mode decides whether a password crosses in clear), as `routes_credential`, and
     the settings that need a new test (a sender address) as `retest`. Others, such as a sender's display name,
     change nothing else.
   - **On offer** is one list, `server::providers::OFFERED`, one line per provider: what makes it, and its connection
     check. Start-up, the outbox, the worker's rounds and the routes read it, so a provider is on offer everywhere or
     nowhere. It is a table in code, not a setting: a real provider enters it with the owner's yes, and its adapter is
     not in the server's binary before. Since 29 Dec 2026 (k-channels-offer) it holds, beside the simulators, those the
     owner approved on 22 Dec 2026: SMTP, SendGrid and HubSpot for email, Twilio for SMS and Firebase for
     push. Each works with the agency's own account only, which the
     platform never has, and none has been run against a real account yet. HubSpot as a CRM is written and not
     decided. Anthropic, Gemini, Groq and OpenAI are approved and still wait: the help chat and the session assistant ask
     whichever AI is connected, and they were written to ask the simulator alone (`a_real_provider_is_never_called`).
   - **State:** `off`, `testing`, `on`, `failing`.
     - A new connection starts in `testing`. It also returns to `testing`, with a new version, when its provider
       changes, when a `retest` or `routes_credential` setting changes, and when one of its provider's secrets is
       set, replaced or deleted. So a key or a host no test has proven is never `on`, nor is a connection left
       without its key, and a late report about the old key is ignored as stale.
     - `testing` becomes `on` only after a test of that version succeeded. A failure in `testing` stays `testing`,
       recording the reason; it never moves the connection anywhere else.
     - Only `on` becomes `failing`, after a failure an adapter reports on the current version. `failing` keeps the
       sending rules of `on`, because the connection has proven itself: the outbox retries with its usual backoff,
       and one success on the same version, or a successful test, brings it back to `on`. The admin sees the
       reason code.
     - In `testing`:
       - a kind that sends to people (email, sms, push) sends only to the tenant's declared test
         recipients. A message to anyone else is not sent:
         - if the connection has been proven, the message is held in the outbox: it stays `pending` with the
           reason `connection.held`, looked at again every `connections.hold_recheck_seconds`, for at most
           `connections.hold_max_hours` (no new delivery state, the way quiet hours defer). Proven
           means it has been `on` since it was created, moved to this provider, or last lifted from `off`; a
           key replaced, a setting changed, then the password entered again (two changes, the second made in
           `testing`) keep it proven. A successful test of the new version sends the held messages; a message
           held longer settles `refused` with `connection.not_on`. Rotating a key or moving a host loses
           no reminder.
         - otherwise (a new connection, one moved to another provider, one back from `off`), its delivery
           settles `refused` with `connection.not_on`, visible in the delivery list, and is never sent later.
         - held messages never outlive what proved the connection: setting `off`, or moving to another
           provider, settles every held message `refused` with `connection.not_on` in the same transaction. Only
           the rows this gate holds: a row deferred for another reason (quiet hours) meets the gate at its next
           claim. A row the dispatcher prepared before that commit is checked again under the same lock right
           before it is sent or written held, and goes back to the queue if the connection changed.
           Nothing held is sent by a provider no test has proven, or after the admin stopped sending.
       - a kind with no recipients (calendar, video, crm, training, content, ai; a calendar is written for its own
         person, who can connect it only once the state is `on`, ADR 049) runs only the connection check of
         `POST .../test`: no person's data leaves until the state is `on`.
       - an inbound message is checked and answered, but its handler does not run.
   - **Off and back:** the admin sets `off` and lifts it on the same `PUT` (`off: true` or `false`). `off` sends
     nothing and accepts no inbound message; back from `off` starts in `testing`, never straight in `on`.
2. **One port for adapters.** `kernel_api::connections::Connections`, beside `Secrets` (ADR 034):
   - `connection(ctx, kind) -> Option<Connection>`: the tenant's connection for a kind. None means no provider is
     set: the feature reads as "not connected", nothing fails.
   - `connections(ctx) -> Vec<Connection>`: every connection of the tenant, `off` included. There is no `inbound`
     kind. An inbound message from provider P is refused when no connection names P (a provider has one kind, so
     at most one does) or that connection is `off`. Its handler runs when that connection is `on` or `failing`.
     In `testing` it is checked and answered, and its handler does not run.
   - `report(ctx, kind, version, outcome)`: what the adapter saw. A report for an older version is ignored, so a
     slow failure cannot mark a newer connection `failing`. The reason is a declared code, never provider text (it
     may echo a credential).
   The tenant comes from `ctx`, as in every port. The port is not a module capability: only adapters use it.
3. **Tenant side.** Behind the settings door (Cedar `edit` on `Settings`, a tenant-wide admin, ADR 029 decision 6):
   - `GET /v1/settings/connections`, `PUT /v1/settings/connections/{kind}` (provider, settings and `off`), and
     `POST /v1/settings/connections/{kind}/test` (one test send to the test recipients, through the adapter).
   - **The test** (25 Dec 2026, c-connection-routes): each adapter gives the test of its provider
     (`ConnectionTester`); a provider without one cannot be tested. The kernel reads the connection and its secrets
     together, under the tenant's connections lock, hands them to that test alone and asks outside any transaction.
     A connection changed, set `off` or left without its key meanwhile keeps nothing of the answer
     (`connection.changed`). A kind without recipients checks the account only.
   - **The test send** (29 Dec 2026, k-channels-offer): `TestSend` tests any email or SMS provider by sending one
     message through the same service as the others, so it proves the key, the sender and a template at once. It goes to
     the first of `messaging.test_recipients` the channel reaches (an SMS under the agency's own prefixes), says in
     the agency's language that it is a test, and names nobody. Without a recipient (`connection.no_test_recipient`),
     or for an agency that is not in production, nothing is sent. It is one message of the agency's own account, not in
     the delivery log and not counted in `sms.monthly_max`.
   - `POST /v1/settings/connections/{kind}/clear-failure` takes the last failure off, for an admin who has read it.
     The state stays: only the provider's answer turns `failing` into `on`. The change row keeps the code.
   - `GET /v1/settings/connections/{kind}/deliveries`: the newest messages of a kind that sends to people, each
     under the reader's own view of its record (Cedar `view` on `Settings` first). State, reason code, attempts and
     times; never the recipient, an address, the text or a provider's words.
   - **A yes before use** (decided 25 Dec 2026, c-email-hubspot): a provider that does more than carry a message, such
     as following who opens it, declares a setting of type `Confirmed`. `GET` gives its words in every language of the
     pack (`confirm`), and `PUT` refuses the provider without a `true` (`connection.not_confirmed`), unless it is
     switched off or stays off. The change row holds who confirmed, when, and the words they said yes to. A help text
     alone was refused: nobody has to read it. A provider whose words are missing in one language stops the start. When
     a provider gains a confirmation after agencies connected it, their connections hold no yes and read as `off`, for
     the adapters, the agency and the operators, until an admin gives it and switches the connection on (`off: false`,
     as for any that is off): it is a stop, so agencies are told first. Messages held by such a connection are never
     sent later (decision 1). Two limits: the words kept are the server's at the time of the yes, as the request
     carries no proof of what was on the screen; and a yes still counts after its words change, so words that ask for
     more are a new setting with its own yes.
   - **Templates of the provider's own** (c-email-hubspot): a provider that writes messages from its templates declares
     the setting in which an agency names them. The view then lists, for each such provider on offer, the messages
     the agency sends on that channel that have none it can use (`templates`), those no agency can switch off first: each would be
     refused. It is said and does not stop the change, since a template can go from the setting, or from the provider,
     at any later time; the refusal at the send stays.
   - **The form is drawn from the declaration** (29 Dec 2026, k-channels-offer): the view gives, for each provider on
     offer, the settings it asks (`offers`: type, required, whether a change deletes its keys or needs a new test, and a
     name in every language) and the names of its keys. The Connections page draws its form from it, so a new provider
     adds its declaration and the labels `connection.setting.<name>`, no page. A setting without its name in every
     language stops the start, as a confirmation without its words does. A setting has one name whichever provider asks
     it. The page sends nothing before every required setting is filled in and every confirmation ticked; the server
     decides again.
   - Its credentials go through `/v1/settings/secrets` (ADR 034).
   - A change writes a change row (who, when, kind, provider, version; settings without a secret). The platform
     operator sees each connection's state, never its settings. The audit log, which operators read too, has the
     provider, `off` as it is stored and the names of the changed settings, never a setting's value (ADR 029 item 4).
   - **A credential follows its address.** Naming a provider counts as a change of address. In the same
     transaction, it deletes every secret of the provider concerned for the tenant (ADR 034's `tenant_secrets`
     rows, with their change rows):
     - a `PUT` that changes a `routes_credential` setting: the secrets of the connection's provider;
     - a `PUT` that creates the connection, or moves it to another provider: the secrets already stored for the
       provider it names, and on a move those of the old provider too.
     So a secret entered before its connection existed, or under another address, is never used by it. The
     connection stays in `testing` and cannot be tested until the secrets are entered again. An admin who cannot
     read a stored password cannot send it to a server of their choosing, whatever order they take.
4. **A person's own credentials in their own store.** A calendar token belongs to a person. It lives in
   `party_secrets`, a separate kernel table sealed as in ADR 034 decision 2, whose associated data adds the party:
   tenant, party, name and version. A token copied to another person, or read as a tenant secret, does not open.
   - Only that person sets and deletes it, through `/v1/me/connections/{kind}`. An admin sees whether it is set,
     never more; no tenant read (`GET /v1/settings/secrets`, `secret_for`) can return it.
   - Adapters read it with `secret_for_party(ctx, name, party)`, only when acting for that person; the fitness rule
     of ADR 034 keeps the same callers.
   - The tenant's connection row still says which provider the agency allows; a person can connect only that one.
   - A person's tokens are deleted in the transaction that ends their last membership of the tenant, by an
     erasure (they hold personal data), and, for every person, when the tenant's connection for that kind
     changes provider or changes a `routes_credential` setting (a calendar server's host, as decision 5 allows).
     Each person is then asked to connect again. A person's token follows its address as a tenant secret does
     (decision 3): nobody's token reaches a provider or a server the agency no longer allows, or one an admin
     who may never read it has just named.
5. **Fixed addresses.** An adapter calls only the hosts its provider declares. The one exception is a host that is
   tenant input (an SMTP server): private, loopback, link-local and internal addresses are refused when the setting
   is written and again when the address is resolved at send. One rule for both: `kernel_api::connections::host`.
   - The adapter connects to the very address it checked: it resolves once, checks, and connects to that address,
     never resolving the name a second time. A name that resolves differently the second time cannot reach an
     internal address.
   - It follows a redirect only to a declared host. A redirect to any other host, a tenant host included, is a
     failure with a reason code.
6. **One conformance suite.** `crates/adapter-conformance` (a dev-only crate) runs the same cases against any
   adapter with its simulator. Every adapter passes it before it lands:
   - no connection: nothing is sent and the feature reads as not connected;
   - tenant A's credential is never used for tenant B (two tenants, one simulator);
   - a retry with the same idempotency key sends once;
   - only the declared hosts are called (and the private-address check for tenant hosts);
   - a failure in `testing` stays `testing`; a failure in `on` reports `failing` with a reason code; no secret
     appears in the reason, a log or an error;
   - a message to a person who is not a test recipient, in `testing`, is refused, never sent later, unless the
     connection is proven: then it is held, sent after a successful test, refused at expiry, at `off` and at a
     move to another provider;
   - a secret entered before its connection, or before a change of address, is not used;
   - the adapter connects to the checked address and follows no redirect to an undeclared host;
   - `testing` sends only to the test recipients, and for a kind without recipients runs the connection check only;
   - `off` sends nothing and accepts no inbound message.
   Building and testing use simulators only. An adapter is called working only after a run against a real account.

## Alternatives

- **One config key per provider setting, read by each adapter:** no shared state, no shared test, each adapter
  with its own reading of "not connected". Rejected.
- **An `inbound` kind:** one row per kind means one provider, but an agency hears from several at once. Replaced by
  `connections(ctx)`.
- **An owner column on `tenant_secrets`:** one table for tenant and person secrets means a tenant read is one
  filter away from a person's token. A separate table with its own access rule keeps the two apart.
- **Connection settings in `config_values`:** they are per provider, checked against the provider's schema, and
  change with the provider; the registry's keys are fixed. Rejected.

## Consequences

- Each connector row builds against `Connections` and `Secrets` and a simulator, and adds no route of its own for
  its settings.
- A provider an agency does not use costs nothing: no row, the feature reads as not connected.
- Removing a provider from a tenant (`off`) keeps its secrets until the admin deletes them.
- The operator console can list connection states for support without reading any tenant setting.

## Enforcement

Tier 1. Each wall has a test and a mutation entry that removes it:
- one tenant's session never reads another tenant's connection (RLS and the session's tenant);
- an undeclared kind or provider, settings that fail the provider's schema, and a secret key in settings are
  refused;
- a stale report does not move the state;
- a person's token does not open as the tenant's or as another person's (associated data), and no admin read
  returns it;
- a private address for a tenant host is refused at write and at send; the adapter connects to the address it
  checked and follows a redirect only to a declared host;
- a provider declared for two kinds is refused at load;
- `testing` lets no person's data leave for a kind without recipients, and back from `off` is `testing`;
- a failure in `testing` keeps it `testing` (never `failing`, never `on`); only a successful test of the current
  version moves it to `on`;
- setting or replacing a provider's secret, or changing a `retest` or `routes_credential` setting, puts the
  connection back in `testing` with a new version, and a report on the old version changes nothing;
- changing a `routes_credential` setting deletes that provider's secrets in the same transaction, and a test
  without them is refused;
- creating a connection, or moving it to a provider, deletes the secrets already stored for the provider it
  names (and on a move the old provider's): a secret entered before the connection is not used by it;
- in `testing`, a message to a non-test recipient is held when the connection is proven (it has been `on` since
  it was created, moved to this provider or last lifted from `off`; two changes in a row keep it proven), and
  refused otherwise; held messages are sent after a successful test and settle `refused` at expiry, at `off`
  and at a move to another provider;
- a person's tokens are gone after their last membership ends, after erasure, after a provider change, and
  after a change of a `routes_credential` setting of that kind's connection;
- an inbound handler runs only when a connection naming the provider is `on` or `failing`;
- the conformance suite, run against the simulator adapter, fails when a wall in it is removed.
