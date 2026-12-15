// The decimal inputs (G63): an integer of cents (`widget: money_cents`) or of hundredths (`widget: hundredths`) on an
// int field is entered as a decimal in the reader's locale and sent as the exact integer; a cleared input sends null.
// The typed text is kept while it is not a value yet (`12,` on the way to `12,50`), marked invalid, and nothing is sent.
import { useEffect, useState } from 'react';
import { scaledInputText, scaledOf } from '@s4/runtime';

type Common = { id: string; 'aria-invalid'?: boolean; 'aria-describedby'?: string; 'aria-required'?: boolean };

export function ScaledInput({ common, value, set, locale, money }: { common: Common; value: unknown; set: (v: number | null) => void; locale: string; money: boolean }) {
  const [text, setText] = useState(() => scaledInputText(value, locale, money));
  // a value set from outside (a reload, a reset) replaces the text unless the text already reads it
  useEffect(() => {
    if (scaledOf(text, locale) !== (value === '' || value === undefined ? null : value)) setText(scaledInputText(value, locale, money));
  }, [value]);
  const n = scaledOf(text, locale);
  return (
    <input
      {...common}
      type="text"
      inputMode="decimal"
      data-widget={money ? 'money_cents' : 'hundredths'}
      aria-invalid={n === undefined ? true : common['aria-invalid']}
      value={text}
      onChange={(e) => {
        setText(e.target.value);
        const v = scaledOf(e.target.value, locale);
        if (v !== undefined) set(v);
      }}
    />
  );
}
