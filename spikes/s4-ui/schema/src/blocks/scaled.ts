// `money_cents` and `hundredths` (G63): form-field widgets for an integer of hundredths, entered as a decimal in the
// reader's locale and sent back as the exact integer (an amount in cents, 150 for 1.5 hours). Config: `widget:
// money_cents` or `widget: hundredths` on an `int` field (the compiler refuses them on any other type,
// `ui.form.widget_not_int`). A client without them shows the field's number box, which sends the same integer.
export const MONEY_CENTS_WIDGET = 'money_cents';
export const HUNDREDTHS_WIDGET = 'hundredths';
/** The widgets whose field must be an `int`. */
export const INT_WIDGETS: readonly string[] = ['minutes', MONEY_CENTS_WIDGET, HUNDREDTHS_WIDGET];
