// The decimal input (x-decimal-ui): a field of type `decimal` is entered in the reader's locale (`12,50` in French) and
// sent as the canonical text the kernel takes (`"12.50"`, exactly the field's scale), never as a float. The typed text
// stays as typed; while it is not a value of the field (`12,` on the way to `12,50`, a third decimal at scale 2) the
// input is marked invalid and the field holds the text (`decimalInput`), so a save is refused by the server for that
// field, never sent as an older value or a rounded one. A field without a usable scale is a plain text box.
import { useEffect, useState } from 'react';
import { decimalInput, decimalInputText, decimalOf } from '@s4/runtime';

type Common = { id: string; 'aria-invalid'?: boolean; 'aria-describedby'?: string; 'aria-required'?: boolean };

export function DecimalInput({ common, value, set, locale, scale }: { common: Common; value: unknown; set: (v: string | null) => void; locale: string; scale: number }) {
  const [text, setText] = useState(() => decimalInputText(value, locale, scale));
  // a value set from outside (a reload, a reset) replaces the text unless the text already holds it
  useEffect(() => {
    if (decimalInput(text, locale, scale) !== (value === '' || value === undefined ? null : value)) setText(decimalInputText(value, locale, scale));
  }, [value]);
  const ok = decimalOf(text, locale, scale) !== undefined;
  return (
    <input
      {...common}
      type="text"
      inputMode="decimal"
      data-decimal-scale={scale}
      aria-invalid={ok ? common['aria-invalid'] : true}
      value={text}
      onChange={(e) => {
        setText(e.target.value);
        set(decimalInput(e.target.value, locale, scale));
      }}
    />
  );
}
