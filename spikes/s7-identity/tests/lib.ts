import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { createHash } from 'node:crypto';

export const ZITADEL = process.env.ZITADEL ?? 'http://id.s7.test:8080';
export const TX = process.env.TX ?? 'http://tx.s7.test:8090';
export const LOCAL = '/local';

export const readJson = <T = any>(p: string): T => JSON.parse(readFileSync(p, 'utf8'));
export const writeJson = (p: string, v: unknown) => {
  mkdirSync(p.slice(0, p.lastIndexOf('/')), { recursive: true });
  writeFileSync(p, JSON.stringify(v, null, 2));
};
export const exists = existsSync;

// Deterministic UUID from a name, so reruns of the setup produce the same seed ids.
export function uid(name: string) {
  const h = createHash('sha256').update(`s7:${name}`).digest('hex');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-4${h.slice(13, 16)}-8${h.slice(17, 20)}-${h.slice(20, 32)}`;
}

export async function http(method: string, url: string, body?: unknown, headers: Record<string, string> = {}) {
  const r = await fetch(url, {
    method,
    headers: { ...(body !== undefined ? { 'content-type': 'application/json' } : {}), ...headers },
    body: body !== undefined ? JSON.stringify(body) : undefined,
    redirect: 'manual',
  });
  const text = await r.text();
  let json: any;
  try { json = text ? JSON.parse(text) : {}; } catch { json = { raw: text.slice(0, 500) }; }
  return { status: r.status, body: json };
}

export const bearer = (t: string) => ({ authorization: `Bearer ${t}` });

export function decodeJwt(t: string) {
  return JSON.parse(Buffer.from(t.split('.')[1], 'base64url').toString());
}
