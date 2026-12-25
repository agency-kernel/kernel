// A person's own time zone in a form (k-reader-time-zone): a text field with `format: time_zone` is entered as an
// IANA zone name. When the record holds none, its edit form starts with the device's zone, which the person saves or
// changes; the app never writes it by itself. The server refuses a name that is no zone it knows.

/** The field is a time zone name (its declared format). */
export function isZoneField(m: { rules?: { format?: string | null } } | undefined): boolean {
  return m?.rules?.format === 'time_zone';
}

/** The device's IANA zone, or null where the platform names none. */
export function deviceZone(): string | null {
  try {
    const z = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return typeof z === 'string' && z ? z : null;
  } catch {
    return null;
  }
}

/** An edit form's values as its record arrives: each laid-out time zone field the record holds none for starts with
 *  the device's zone, the person's answer for them to save or change (the record keeps none until they save). */
export function withDeviceZone(values: Record<string, any>, fields: string[], meta: { fields?: { name: string; rules?: { format?: string | null } }[] } | null | undefined): Record<string, any> {
  const d = deviceZone();
  if (!d) return values;
  const out = { ...values };
  for (const n of fields) {
    const v = out[n];
    if (isZoneField(meta?.fields?.find((f) => f.name === n)) && (v === null || v === undefined || v === '')) out[n] = d;
  }
  return out;
}

let known: string[] | null = null;
/** The zones the platform knows, the current value first when it is not among them (the server checks it). */
export function zoneChoices(current: unknown): string[] {
  known ??= typeof (Intl as any).supportedValuesOf === 'function' ? ((Intl as any).supportedValuesOf('timeZone') as string[]) : [];
  return typeof current === 'string' && current && !known.includes(current) ? [current, ...known] : known;
}
