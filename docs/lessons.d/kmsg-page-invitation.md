# Findings: lane K-MSG, row k-page-invitation (what an invitation's link shows, server part)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-page-1 | The page of an invitation's link needs an answer before anyone signs in, and a second set of rules for "does this link work" would drift from the redeem's | The read runs the redeem itself and rolls it back: shown exactly when it would sign the invitee in, and nothing is used up | `the_page_of_a_link_shows_who_invites_and_nothing_of_a_dead_one`; mutations kmsg-page-kept, kmsg-page-linked | 006 | enforced |
| kmsg-page-2 | A signed-out reader could learn from the refusals whether an invitation exists, was used or replaced | One answer for every link that does not work, and a working one says the unit, the roles there and the end, nothing else | the same test; mutations kmsg-page-one-answer, kmsg-page-roles | 006 | enforced |
| kmsg-page-3 | A read with no token can be asked without end | It takes the attempts of the client address that a redeem takes | `looking_at_links_is_limited_per_client_address`; mutation kmsg-page-limit | 006 | enforced |
| kmsg-page-4 | A round below what the pack takes answered `field.below_min` for a link that exists and "unusable" for one that does not | A signed-out read lists the errors that are the platform's own and gives everything else the one answer, instead of listing the refusals it knows | the same test (rounds 0 and -1, on a live and a used link); mutation kmsg-page-round | 006 | enforced |
| kmsg-page-5 | A suspended person was shown a working link and the role they had lost | What a person "has" is their live roles less the ones their status takes away; with none left the link is as dead as any | the same test; mutations kmsg-page-closed, kmsg-page-lost-role | 004, 006 | enforced |
| kmsg-page-6 | A signed-out read let the errors that are the platform's own through, and no test held that one of them, an agency being moved, is the same for a link that exists and one that does not | Each error a signed-out read lets through is asked for with a live id and an unknown one, and compared whole: status, headers and body | `while_an_agency_moves_every_link_gets_the_same_answer`; mutation kmsg-page-moving | 006 | enforced |
