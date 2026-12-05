// `minutes` (G62): a form-field widget for an integer of minutes after local midnight (an availability's or a
// proposal's `start_minute`), entered as a time of day and sent back as the integer. Config: `widget: minutes` on an
// `int` field (the compiler refuses it on any other type, `ui.form.widget_not_int`). A client without it shows the
// field's number box, which sends the same integer.
export const MINUTES_WIDGET = 'minutes';
