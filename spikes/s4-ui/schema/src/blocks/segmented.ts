// `segmented` (back-office block B8): a form-field widget for a closed list (a field's declared options), shown as
// one row of choices instead of a select. Config: `widget: segmented` on a form field. A list longer than the
// widget holds, a field without options, or a client without the widget falls back to the select.
export const SEGMENTED_WIDGET = 'segmented';
/** Most options one segmented row shows; longer lists keep the select. */
export const SEGMENTED_MAX_OPTIONS = 5;
