# 043. Learning content of an outside platform: a short-lived link to the page of the class

- **Status:** proposed
- **Date:** 2026-12-25

## Context

An agency that pays for a learning platform wants its people to open the page of a pupil's class from here, without a
second account. Platforms do this with a signed link: whoever holds it is in. The one who asks may be a minor, and the
platform needs to know nothing of them.

## Decision

1. **The port gives a link, nothing else.** `kernel_api::content::LearningContent::link(reader, now)` answers an address
   and the time it closes. No content passes through this product and none is kept.
2. **The platform learns the page alone.** No name, id, class or role of the person is sent.
3. **The server decides who gets one.** `content.roles` lists the roles (none by default). The gate checks the signed-in
   person's own roles before it reads anything else; a page that hides the button is a convenience, not the rule. It
   asks `offered`, which answers like the link would and calls nobody, and asks for the link at the click. The
   person whose class it is must be one the reader may see. The button opens an https address on one of the agency's
   `link_hosts`, and a path of the server that answered. Such a path opens on the API's host, also when the page comes
   from another one, and is not checked against `link_hosts`.
4. **The agency writes the page of each class.** `content.pages` holds `class=page`, the class by its code in the
   agency's own list. Two classes may open one page. A class not listed has no link: no page is guessed.
5. **The pack says whose class it is.** `packs/<pack>/content.yaml` names the entity, its reference to the class and the
   field of the class that is the code. Without the file the route finds nothing.
6. **Short-lived.** A link closes after `content.link_seconds` (60 by default, 10 to 600; an agency may only lower the
   platform's number). It is made when asked for, never stored, never logged, and its answer is not cached. The platform
   enforces the end, so the time is part of what it signs.
7. **One gate.** `adapter-content` holds the only way to a platform, over the proven `content` connection (ADR 037).
8. **The simulator** calls nothing. Its links lead to `/test/content/{tenant}` on this server, signed with the agency's
   key. The page exists in a testkit build and for a test agency only.

## Consequences

- A link can be passed on while it lives. The short life bounds that; a platform that can bind a link to one use should.
- A real platform is one more `Service` and its declaration. One that cannot end a link at the time asked does not fit
  this port. It says "tested on a simulator" until a real run.

## Rejected

- **An account per person on the platform.** It would send minors' names out for a page that needs none.
- **The link inside the person's record.** Every reader of the record would hold it, and it would outlive its time.
