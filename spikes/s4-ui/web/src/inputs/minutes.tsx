// The time-of-day input (G62): a field of minutes after local midnight (`widget: minutes` on an int field) is entered
// as a time and sent as the integer; a cleared input sends null. The browser's time input picks 00:00 to 23:59: a
// stored end of the day (1440, `24:00`) shows empty and is kept until the user picks another time.
import { minutesOf, minutesText } from '@s4/runtime';

type Common = { id: string; 'aria-invalid'?: boolean; 'aria-describedby'?: string; 'aria-required'?: boolean };

export function MinutesInput({ common, value, set }: { common: Common; value: unknown; set: (v: number | null) => void }) {
  const shown = minutesText(value);
  return (
    <input
      {...common}
      type="time"
      step={60}
      data-widget="minutes"
      value={shown && shown !== '24:00' ? shown : ''}
      onChange={(e) => {
        const n = minutesOf(e.target.value);
        if (n !== undefined) set(n);
      }}
    />
  );
}
