import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';

// Independent permission oracle for the security tests. Written by hand from the agencies' access rules,
// as an action → roles matrix: it does not read cedar.yaml and does not call the runtime's decide().
// If the compiler (or the Cedar fixture) and this table disagree, the security test fails.
//
// Pages: a role may open a page when it may read at least one of the page's bindings (the rule the
// agencies state for links: "a link may only lead to a page that shows the user something").

type Table = Record<string, string[]>;
export type Oracle = { queries: Table; commands: Table; plugins: Table; pages: Table; calls: Table };

/** The entity each declared module route acts on (crates/server/routes.yaml, read by hand): its module decides it. */
export const CALL_ENTITY: Record<string, string> = { 'occurrences.edit': 'occurrence', 'occurrences.create': 'occurrence', 'occurrences.join': 'occurrence', 'occurrences.board': 'occurrence', 'occurrences.assignment': 'occurrence', 'occurrences.board_stroke': 'occurrence', 'occurrences.board_clear': 'occurrence', 'occurrences.board_drawer': 'occurrence', 'occurrences.hand': 'occurrence', 'occurrences.watch': 'occurrence', 'occurrences.guest_links': 'occurrence', 'occurrences.guest_link_make': 'occurrence', 'occurrences.guest_link_revoke': 'occurrence', 'occurrences.rating': 'occurrence', 'occurrences.assistant': 'occurrence', 'occurrences.chat': 'occurrence', 'occurrences.chat_send': 'occurrence', 'bookings.attendance': 'occurrence', 'content.link': 'individual', 'content.offered': 'individual', 'series.create': 'series' };

export const ORACLE: Record<string, Oracle> = {
  'northwind-care': {
    queries: {
      'q.occurrences.mine_today': ['carer'],
      'q.occurrence.one': ['carer', 'coordinator'],
      'q.care_tasks.by_occurrence': ['carer', 'coordinator'],
      'q.kpi.mine': ['carer'],
      'q.me.profile': ['carer', 'coordinator'],
      'q.occurrences.range': ['coordinator'],
      'q.kpi.today': ['coordinator'],
      'q.reports.late': ['coordinator'],
      'q.invoices.month': ['coordinator'],
      'q.inbox': ['carer', 'coordinator'],
    },
    commands: {
      'occurrence.check_in': ['carer'],
      'occurrence.complete': ['carer'],
      'care_task.mark_done': ['carer'],
      'report.submit': ['carer'],
      'incident.report': ['carer', 'coordinator'],
      'occurrence.reschedule': ['coordinator'],
      'occurrence.create': ['coordinator'],
      'report.remind': ['coordinator'],
      'invoice.send': ['coordinator'],
    },
    calls: {},
    plugins: {
      'esign.request': ['coordinator'],
      'esign.cancel': [],
    },
    pages: {
      'page.round': ['carer'],
      'page.visit': ['carer', 'coordinator'],
      'page.me': ['carer', 'coordinator'],
      'page.planning': ['coordinator'],
      'page.team': ['coordinator'],
    },
  },
  brightpath: {
    queries: {
      'q.occurrences.range': ['planner'],
      'q.occurrences.mine_week': ['tutor'],
      'q.resources.rooms': ['planner'],
      'q.kpi.unfilled_slots': ['planner'],
      'q.engagements.needing_slots': ['planner'],
      'q.parties.learners': ['planner', 'finance'],
      'q.party.one': ['planner', 'tutor'],
      'q.reports.by_beneficiary': ['planner', 'tutor'],
      'q.cohorts.list': ['planner'],
      'q.invoices.list': ['finance'],
      'q.kpi.finance': ['finance'],
    },
    commands: {
      'occurrence.reschedule': ['planner'],
      'occurrence.create': ['planner'],
      'party.update': ['planner'],
      'attendance.mark': ['tutor'],
      'report.submit': ['tutor'],
      'invoice.send': ['finance'],
      'invoice.void': ['finance'],
    },
    calls: {},
    plugins: {
      'esign.request': ['finance'],
      'esign.cancel': [],
    },
    pages: {
      'page.planning': ['planner'],
      'page.learners': ['planner', 'tutor', 'finance'],
      'page.cohorts': ['planner'],
      'page.analytics': ['planner', 'finance'],
      'page.invoices': ['finance'],
      'page.my_week': ['tutor'],
    },
  },
  // Back-office learner module, both agencies: managers and coordinators read and act on learners; the API
  // narrows coordinators to their own sites (not a screen question).
  'oakridge-tutoring': {
    // Drop-in sessions (f-permanences): only tutors read the drop-ins offered to them, so only they get the page.
    // Sessions (planning step 14): the pack's policies let coordinators (their sites) and tutors (their sessions) see
    // and change occurrences; managers have no occurrence policy.
    // Reports (policies.cedar "report sections"): managers view; coordinators (sites) and tutors (own) view and edit,
    // and a section command is an edit. Families: none.
    queries: { 'q.settings': ['manager', 'coordinator', 'tutor'], 'q.inbox': ['manager', 'coordinator', 'tutor'], 'q.drop_ins': ['tutor'], 'q.report_sections.list': ['manager', 'coordinator', 'tutor'], 'q.report_section.one': ['manager', 'coordinator', 'tutor'], 'q.report_section.history': ['manager', 'coordinator', 'tutor'], 'q.report_scores.list': ['manager', 'coordinator', 'tutor'], 'q.report_score.one': ['manager', 'coordinator', 'tutor'], 'q.sessions.list': ['coordinator', 'tutor'], 'q.sessions.calendar': ['coordinator', 'tutor'], 'q.session.one': ['coordinator', 'tutor'], 'q.session.history': ['coordinator', 'tutor'], 'q.learners.list': ['manager', 'coordinator'], 'q.learner.one': ['manager', 'coordinator'], 'q.learners.kpis': ['manager', 'coordinator'], 'q.cohorts.list': ['manager', 'coordinator'], 'q.org_units.list': ['manager', 'coordinator'] },
    commands: { 'report_section.update': ['coordinator', 'tutor'], 'report_section.hand_in': ['coordinator', 'tutor'], 'report_section.approve': ['coordinator', 'tutor'], 'report_section.send_back': ['coordinator', 'tutor'], 'report_section.reopen': ['coordinator', 'tutor'], 'report_score.update': ['coordinator', 'tutor'], 'occurrence.cancel': ['coordinator', 'tutor'], 'occurrence.move': ['coordinator', 'tutor'], 'learner.create': ['manager'], 'learner.update': ['manager', 'coordinator'], 'learner.archive': ['manager', 'coordinator'], 'learner.reactivate': ['manager', 'coordinator'], 'learner.assign_group': ['manager', 'coordinator'] },
    // Module routes: the edit route is an `edit` on the occurrence (coordinator-scope, tutor-own). The join route
    // (G11) is a `view` on the occurrence for the same two roles; which of them gets a link (a participant inside
    // the join window) is the server's answer per request, not a compile-time one. The whiteboard routes (row
    // k-call-whiteboard: read, stroke, clear, choose who draws) are `view` on the occurrence too, under the join rules:
    // who reads and who draws is the module's answer per request.
    calls: {
      'occurrences.edit': ['coordinator', 'tutor'],
      'occurrences.join': ['coordinator', 'tutor'],
      'occurrences.board': ['coordinator', 'tutor'],
      // row k-assign-board-ui: the proposed split of a group session, an `edit` on it (who sees all its parts: the server)
      'occurrences.assignment': ['coordinator', 'tutor'],
      'occurrences.board_stroke': ['coordinator', 'tutor'],
      'occurrences.board_clear': ['coordinator', 'tutor'],
      'occurrences.board_drawer': ['coordinator', 'tutor'],
      // row k-call-controls: a hand raised or lowered in the call, a `view` on the occurrence under the join rules
      'occurrences.hand': ['coordinator', 'tutor'],
      'occurrences.watch': ['coordinator', 'tutor'],
      // row k-call-guests part 3: an organiser's guest links, a `view` on the occurrence (who organises: the server)
      'occurrences.guest_links': ['coordinator', 'tutor'],
      'occurrences.guest_link_make': ['coordinator', 'tutor'],
      'occurrences.guest_link_revoke': ['coordinator', 'tutor'],
      // row k-call-rating: how the call went, a `view` on the occurrence under the join rules (who is asked: the server)
      'occurrences.rating': ['coordinator', 'tutor'],
      // f-ai-assistant: the session assistant, a `view` on the occurrence under the join rules (who is offered it: the server)
      'occurrences.assistant': ['coordinator', 'tutor'],
      // row k-call-chat-files: the call's chat, a `view` on the occurrence under the join rules (who reads and writes: the server)
      'occurrences.chat': ['coordinator', 'tutor'],
      'occurrences.chat_send': ['coordinator', 'tutor'],
      // ADR 043: a `view` on the learner; which of these roles gets a link (`content.roles`) is the server's answer
      'content.link': ['manager', 'coordinator'],
      'content.offered': ['manager', 'coordinator'],
    },
    plugins: {},
    pages: { 'page.settings': ['manager', 'coordinator', 'tutor'], 'page.drop_ins': ['tutor'], 'page.reports': ['manager', 'coordinator', 'tutor'], 'page.report': ['manager', 'coordinator', 'tutor'], 'page.sessions': ['coordinator', 'tutor'], 'page.calendar': ['coordinator', 'tutor'], 'page.learners': ['manager', 'coordinator'], 'page.cohorts': ['manager', 'coordinator'] },
  },
  'lumen-learning': {
    queries: {
      'q.learners.list': ['manager', 'coordinator'],
      'q.learner.one': ['manager', 'coordinator'],
      'q.learners.active': ['manager', 'coordinator'],
      'q.learners.archived': ['manager', 'coordinator'],
      'q.learners.remote': ['manager', 'coordinator'],
      'q.cohorts.list': ['manager', 'coordinator'],
      'q.org_units.list': ['manager', 'coordinator'],
    },
    commands: { 'learner.create': ['manager'], 'learner.update': ['manager', 'coordinator'], 'learner.archive': ['manager', 'coordinator'], 'learner.assign_group': ['manager', 'coordinator'] },
    calls: {},
    plugins: {},
    pages: { 'page.learners': ['manager', 'coordinator'], 'page.learner_new': ['manager'], 'page.learner_edit': ['manager', 'coordinator'] },
  },
};

export const allowed = (t: Table, id: string, roles: string[]) => (t[id] ?? []).some((r) => roles.includes(r));

// Modules (gap 4): what a module that is off provides is never sent, whatever the roles. Read here straight from the
// pack's module manifests (not through the compiler's loader): entity → module and block → module.
const PACKS = new URL('../../../../packs/', import.meta.url).pathname;
export type ModuleMap = { entity: Record<string, string>; block: Record<string, string> };
export function moduleMap(): ModuleMap {
  const out: ModuleMap = { entity: {}, block: {} };
  for (const pack of readdirSync(PACKS)) {
    const dir = join(PACKS, pack, 'modules');
    if (!existsSync(dir)) continue;
    for (const f of readdirSync(dir).filter((x) => x.endsWith('.yaml'))) {
      const m = parse(readFileSync(join(dir, f), 'utf8'));
      for (const e of m.provides?.entities ?? []) out.entity[e] = m.id;
      for (const b of m.provides?.blocks ?? []) out.block[b] = m.id;
    }
  }
  return out;
}
