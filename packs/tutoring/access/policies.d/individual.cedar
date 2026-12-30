// ---- begin: children as people (G41, lane KG-READ) ----
// A guardian reads each child they have legal authority for (their parent memberships' children) as a person, in
// summary only (individual.yaml `access.summary`: name, kind, site, school level, status; every other field reads
// null for them). Learners only, and never `view`: no other field, no internal field, no write.
@id("parent-children-summary")
permit (principal in Role::"parent", action == Action::"view_summary", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" };
// ---- end: children as people (G41) ----
// ---- begin: a child's contacts for their guardian (f-guardian-child) ----
// A guardian reads each child's `guardian_view` fields (individual.yaml: contacts, address, birth date, gender) next to
// the summary; the kernel binds them to the caller's own children. Learners only.
@id("parent-children-contacts")
permit (principal in Role::"parent", action == Action::"view_guardian", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" };
// ---- end: a child's contacts for their guardian ----
// ---- begin: a parent adds their child (f-guardian-child) ----
// A parent creates the record of one of their children (listed in their parent membership): a learner of a site where
// they are a parent, never suspended or archived. Nobody else's, no other kind; they set its `guardian_view` fields
// as they read them. A child who already has a learner record gets no second one from them (kernel
// `check_kind_held`): staff closed or keep that one.
// What lets anyone read a person beyond the site (read_scopes.cedar) is not theirs to set: no department, programme or
// follower (`managed_by`; on a create `manager` holds for any follower named, one without an account too)
// (k-parent-adds-child-fields).
@id("parent-adds-child")
permit (principal in Role::"parent", action == Action::"create", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" && Role::"parent".units.contains(resource.site) && resource.status != "suspended" && resource.status != "archived" &&
  !(resource has department) && !(resource has programme) && !(resource has manager) };
// A parent sees their children's memberships (the record rule `individual.actor_not_member` reads them as visible).
@id("parent-children-memberships")
permit (principal in Role::"parent", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant && Role::"parent".children.contains(resource.actor) };
// ---- end: a parent adds their child ----
// ---- begin: a tutor adds a pupil (k-tutor-adds-pupil) ----
// Someone a tutor meets at a session who is not on the books yet: a learner without an account, at a site where they
// tutor, never suspended or archived. No other kind and no other site. Off until the agency lists tutors among who adds
// pupils (`people.create_pupil_roles`), and for each tutor until staff give them the right on their own record
// (`adds_pupils`, `access.person_rights`, k-tutor-creates-pupil). It opens no reading: the pupil belongs to the site's staff, who take it on. So
// what lets anyone read a person beyond the site (read_scopes.cedar) is left for them: no department, programme or
// follower.
@id("tutor-adds-pupil")
permit (principal in Role::"tutor", action == Action::"create", resource is Individual)
when { resource.tenant == principal.tenant && !(resource has actor) && resource.kind == "learner" && Role::"tutor".units.contains(resource.site) && resource.status != "suspended" && resource.status != "archived" &&
  Role::"tutor".rights.contains("adds_pupils") && !(resource has department) && !(resource has programme) && !(resource has manager) };
// ---- end: a tutor adds a pupil ----
// ---- begin: a remote coordinator adds people (k-remote-coordinator-creates) ----
// A tutor, a pupil or a parent who takes part at a distance only: nobody seen in person, nobody whose mode is not said,
// no staff. Where they read people at large (`people.read_scopes`): the whole agency, or the sites they manage. Off
// until the agency lists them among who adds that kind of person (`people.create_*_roles`). It opens no reading and no
// change: what is internal stays with the site, so they set none of it. Nor do they add a record to an account that
// exists, whose rights it would change, nor a closed one, nor what lets anyone read a person beyond the site
// (read_scopes.cedar): the department, the programme and who follows them stay with the site's staff.
@id("remote-coordinator-adds-people")
permit (principal in Role::"remote_coordinator", action == Action::"create", resource is Individual)
when {
  resource.tenant == principal.tenant &&
  (resource.kind == "tutor" || resource.kind == "learner" || resource.kind == "guardian") &&
  resource has modes && resource.modes.contains("remote") && !(resource.modes.contains("in_person")) &&
  !(resource has actor) && resource.status != "suspended" && resource.status != "archived" &&
  !(resource has department) && !(resource has programme) && !(resource has manager) &&
  (Role::"remote_coordinator".reads.contains("agency") ||
   (Role::"remote_coordinator".reads.contains("site") && resource.site in Role::"remote_coordinator".scope))
};
// ---- end: a remote coordinator adds people ----
// ---- begin: a parent edits their child (f-guardian-child) ----
// A parent changes their child's `guardian_update` fields (individual.yaml: the names and the fields they read): a
// learner listed in their parent membership, not archived. The kernel binds it to the caller's own children, acting
// as themself, and to an update that sets nothing else; the site, status, kind and account stay with staff.
@id("parent-edits-child")
permit (principal in Role::"parent", action == Action::"guardian_update", resource is Individual)
when { resource.tenant == principal.tenant && resource has actor && Role::"parent".children.contains(resource.actor) && resource.kind == "learner" && resource.status != "archived" };
// ---- end: a parent edits their child ----
