// Compiled documents: what clients receive.
import type { SizeClass } from './common.ts';
import type { DocPersonal } from './personal.ts';

// ---------------------------------------------------------------------------------------------
// Compiled screen document (`screen/1`): what clients receive. Labels are resolved for the locale,
// `at:` overrides are resolved for the size class, pruned nodes are gone.
export type ReasonCode = { code: string; params: Record<string, string> };
export type DocAction =
  | { kind: 'command'; command: string; args?: Record<string, string>; label: string; confirm?: { text: string; danger?: boolean }; presentation?: string; icon?: string; tone?: string; on_success?: unknown; show_if?: string; form?: { route: string; args?: Record<string, string> }; when_unavailable?: 'hide' }
  | { kind: 'route'; route: string; args?: Record<string, string>; label?: string; show_if?: string; call?: string; icon?: string; tone?: string }
  | { kind: 'link'; href: string; label: string; show_if?: string }
  /** A link the GET module route `call` answers (its `field`), offered only on a URL whose host is in `hosts`; with
   * `offered`, offered while that route answers and asked for at the click. */
  | { kind: 'link_from'; call: string; field: string; offered?: { call: string }; args?: Record<string, string>; hosts: string[]; label: string; show_if?: string }
  | { kind: 'plugin'; plugin: string; args?: Record<string, string>; label: string }
  /** k-list-refresh: reads the blocks `nodes` of the document again (only those this principal got). */
  | { kind: 'refresh'; nodes: string[]; label: string; icon?: string; show_if?: string };
export type DocNode =
  | { type: 'stack'; id: string; gap: number; children: DocNode[] }
  | { type: 'grid'; id: string; gap: number; personal?: DocPersonal; children: (DocNode & { span: number })[] }
  | { type: 'split'; id: string; ratio: [number, number]; collapse?: 'stack' | 'tabs'; labels: { primary: string; secondary: string }; primary: DocNode[]; secondary: DocNode[] }
  | { type: 'tabs'; id: string; variant?: string; tabs: { id: string; label: string; children: DocNode[] }[]; presets?: { target: string; items: { id: string; label: string; where?: unknown }[] } }
  | { type: 'region'; id: string; label: string; collapse?: 'sheet'; drawer?: { open_on: string; close: DocAction; presentation?: 'inline'; subtitle?: string }; collapsible?: { label: string; collapsed: boolean }; title?: { icon?: string; count?: { query: string } }; children: DocNode[] }
  | { type: 'repeat'; id: string; source: string; max: number; template: DocNode }
  | { type: 'block'; id: string; block: string; props: Record<string, any>; actions: DocAction[]; variant?: string; density?: string; show_if?: string; fallback_of?: string };
/** The header's mode switch as the document carries it: labels resolved, only the options this principal may open,
 * at least two (else not sent). */
/** The inbox bell as the document carries it: reached by this principal and drawn by this client (else not sent). */
export type DocBell = { query: string; route: string; args?: Record<string, string>; label?: string };
/** G-PCC-PW10: the user menu as the document carries it: labels resolved, the items and the name this principal may
 * reach (else gone). */
export type DocUserMenu = { name_from?: { query: string; field: string }; role?: string; items: { label: string; route: string; args?: Record<string, string>; icon?: string }[] };
export type DocModeSwitch = { label: string; options: { label: string; route: string; args?: Record<string, string>; icon?: string; id?: string }[] };
/** A search source as the document carries it: label resolved, reached by this principal (else not sent). */
export type DocSearchSource = { id: string; label: string; query: string; label_field: string; details?: string[]; route: string; arg: string };
export type DocNavBadge = { query: string; count: 'total' | 'unread' | 'to_book' };
export type DocNavItem = { id: string; label: string; icon: string; route?: string; args?: Record<string, string>; href?: string; group?: string; place?: 'footer'; help?: true; badge?: DocNavBadge; contexts?: string[] };
export type ScreenDoc = {
  format: 'screen/1';
  kind: 'screen';
  tenant: string;
  page: string;
  route: string;
  title: string;
  key: { bundle: string; roles: string[]; size_class: SizeClass; client: string; caps: string; locale: string };
  /** `sizes`: the size classes with a theme file of their own (`<scheme>-<density>-<size>`); the client reads that file at those sizes. */
  theme: { scheme: string; density: string; ref: string; sizes?: SizeClass[] };
  nav: { pattern: 'bottom-tabs' | 'rail' | 'sidebar'; tab_labels?: false; items: DocNavItem[]; more: DocNavItem[]; groups: { id: string; label: string; icon?: string; collapsed?: boolean }[]; quick_actions: DocAction[]; search?: { sources: DocSearchSource[] }; scheme_switch?: true; popups?: true; mode_switch?: DocModeSwitch; user_menu?: DocUserMenu; bell?: DocBell; sign_out?: { end_session?: string } };
  data: Record<string, { query: string; args?: Record<string, string> }>;
  root: DocNode;
  fallbacks: { node: string; from: string; to: string; reason: ReasonCode }[];
  strings: Record<string, string>;
  /** G-PCW-58: the name of the texts file (`texts/<tenant>/<locale>-<content hash>.json`) that holds the fixed runtime families
   *  (RUNTIME_FAMILIES) this document left out of `strings`, read once per locale and joined under `strings`. Absent:
   *  `strings` is whole (a document as compileScreen returns it, before a build splits it). */
  texts?: string;
  /** Each declared module route the document still names (after pruning): how to post to it and its input. */
  calls?: Record<string, DocCall>;
};
/** One input of a module route's request body. `only_if`: shown and sent only while another input has one of these values.
 * A `list` holds ids separated by commas (the rows a page selected, or several references picked from a source).
 * `widget: minutes` on an `int`: minutes after local midnight, drawn as a time of day and sent as the int (G-PCW-36, as
 * a records field's G62 widget).
 * A `bool` is a yes/no box, sent as a boolean: a required one starts at no, as its empty box shows (G-PCW-42).
 * `under`: the route reads this input inside that object of its body (a new record's fields, beside what the route itself
 * reads).
 * `expected`: the route takes the write without it, but it should have one while every other input named here has one of
 * these values ('' for none chosen; no input named: always). The form warns while it is empty, it never stops the save. */
export type CallInput = { name: string; type: 'choice' | 'date' | 'time' | 'datetime' | 'int' | 'text' | 'bool' | 'ref' | 'list'; widget?: 'minutes'; under?: string; required?: boolean; options?: string[]; only_if?: Record<string, string[]>; expected?: Record<string, string[]> };
/** How a preview's check reads: well, to look at, or nothing to check against. */
export type CheckTone = 'success' | 'warning' | 'muted';
/**
 * `at`: the input a refusal is about, by reason code, for the reasons that name none. `preview`: the routes manifest
 * marks the route as honouring `?dry_run=true` (never sent otherwise). `affects`: the key of the answer's list of the
 * records the write makes or changes (a preview shows how many and the last one's start). `conflicts`: the reason code
 * whose `conflicts` (visible ones) and `hidden` (a count) params list clashing records. `checks`: the states a preview's
 * `checks` answer per input (availability, the room's seats), each with its tone; warnings only, a state not named here
 * is not shown.
 */
export type DocCall = { method: string; path: string; input: CallInput[]; at?: Record<string, string>; preview?: boolean; affects?: string; conflicts?: string; checks?: Record<string, CheckTone> };
export type UpdateRequiredDoc = { format: 'screen/1'; kind: 'update_required'; tenant: string; reason: ReasonCode; text: string };

/** The route a renderer asks for when the address names none: the tenant's home (`screens.home`, or its variants
 *  when `screens.routes` declares this route). */
export const HOME_ROUTE = 'page.home';
