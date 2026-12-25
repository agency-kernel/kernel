// A time zone field (k-reader-time-zone, `format: time_zone`): a list of the zones the browser knows. An edit form
// whose record holds none starts with the device's zone (`withDeviceZone`).
import { zoneChoices } from '@s4/runtime';

type Common = { id: string; 'aria-invalid'?: boolean; 'aria-describedby'?: string; 'aria-required'?: boolean };

export function ZoneInput({ common, value, set, nullable }: { common: Common; value: unknown; set: (v: string | null) => void; nullable: boolean }) {
  const empty = value === null || value === undefined || value === '';
  return (
    <select {...common} data-widget="time_zone" value={empty ? '' : String(value)} onChange={(e) => set(e.target.value === '' ? null : e.target.value)}>
      {(nullable || empty) && <option value="">—</option>}
      {zoneChoices(value).map((z) => (
        <option key={z} value={z}>
          {z}
        </option>
      ))}
    </select>
  );
}
