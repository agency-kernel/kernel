// Declared config (ADR 024) and tenant config. Keys, defaults and scopes live in config/keys.json; tenant overrides in
// config/tenants.json. Code reads values only through cfg(); a fitness test checks declared = read.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const CONFIG_DIR = fileURLToPath(new URL('../../config/', import.meta.url));
const read = (f: string) => JSON.parse(readFileSync(CONFIG_DIR + f, 'utf8'));

type KeyDecl = { default: number | string | boolean | string[]; scope: 'platform' | 'tenant'; min?: number; max?: number };
const KEYS: Record<string, KeyDecl> = Object.fromEntries(Object.entries(read('keys.json')).filter(([k]) => !k.startsWith('$'))) as Record<string, KeyDecl>;

export type Branding = { primary: string; background: string; text: string; logo: string };
export type Tenant = {
  id: string; name: string; agency_code: string | null; custom_domain: string | null; branding: Branding; locale: string;
  sso?: { realm: string; org: string; issuer: string; label: Record<string, string> }; enrolment: 'offer' | 'off'; config: Record<string, unknown>;
};
const doc = read('tenants.json');
export const NEUTRAL: Omit<Tenant, 'id' | 'agency_code' | 'custom_domain' | 'enrolment' | 'config'> & { id: '' } = { id: '', ...doc.neutral };
export const TENANTS: Record<string, Tenant> = Object.fromEntries(
  Object.entries(doc.tenants).map(([id, t]) => [id, { id, ...(t as object) } as Tenant]));
export const tenant = (id: string | null | undefined) => (id && Object.hasOwn(TENANTS, id) ? TENANTS[id] : undefined);
export const tenantByCode = (code: string) => Object.values(TENANTS).find((t) => t.agency_code === code.trim().toUpperCase());
export const tenantByDomain = (host: string) => Object.values(TENANTS).find((t) => t.custom_domain === host.toLowerCase());

// Runtime overrides exist only for the test API (ADR 023): they let a test lower a limit without a restart.
const overrides = new Map<string, unknown>();
export function setOverride(key: string, value: unknown, tenantId?: string) {
  if (!KEYS[key]) throw new Error(`undeclared config key ${key}`);
  overrides.set(`${tenantId ?? ''}|${key}`, value);
}
export const clearOverrides = () => overrides.clear();

// A value: the platform's (default or test override), lowered by the tenant's for tenant-scoped keys, clamped to
// the declared bounds. A tenant can never raise a limit above the platform's.
export function cfg<T = number>(key: string, tenantId?: string): T {
  const d = KEYS[key];
  if (!d) throw new Error(`undeclared config key ${key}`);
  const platform = overrides.has(`|${key}`) ? overrides.get(`|${key}`) : d.default;
  if (typeof d.default !== 'number') return platform as T;
  let v = Number(platform);
  if (d.scope === 'tenant' && tenantId) {
    const t = tenant(tenantId);
    const tv = overrides.has(`${tenantId}|${key}`) ? overrides.get(`${tenantId}|${key}`)
      : t && Object.hasOwn(t.config, key) ? t.config[key] : undefined;
    if (tv !== undefined) v = Math.min(v, Number(tv));
  }
  return Math.min(d.max!, Math.max(d.min!, v)) as T;
}
export const keyDecl = (key: string) => KEYS[key];
export const declaredKeys = () => Object.keys(KEYS);

// Translations: one file per locale, keys `reason.<code>` and `ui.<name>`.
export const LOCALES: Record<string, Record<string, string>> = { en: read('i18n/en.json'), fr: read('i18n/fr.json') };
export function pickLocale(acceptLanguage: string | undefined, fallback: string) {
  for (const part of (acceptLanguage ?? '').split(',')) {
    const l = part.split(';')[0].trim().slice(0, 2).toLowerCase();
    if (Object.hasOwn(LOCALES, l)) return l;
  }
  return Object.hasOwn(LOCALES, fallback) ? fallback : 'en';
}
export const t = (locale: string, key: string) => LOCALES[locale]?.[key] ?? LOCALES.en[key] ?? key;
