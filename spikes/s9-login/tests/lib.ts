import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { createHmac } from 'node:crypto';
import { createRequire } from 'node:module';
import { execSync } from 'node:child_process';

export const LOCAL = process.env.S9_LOCAL!;
export const ZITADEL = 'http://localhost:18080';
export const LOGIN = 'http://login.s9.localhost:18100';
export const APP = 'http://app.s9.localhost:18090';
export const ALPHA_DOMAIN = 'http://learn.alpha.localhost:18090';
export const ADMIN_TOKEN = process.env.ADMIN_TOKEN!;

export const readJson = <T = any>(p: string): T => JSON.parse(readFileSync(p, 'utf8'));
export const writeJson = (p: string, v: unknown) => { mkdirSync(p.slice(0, p.lastIndexOf('/')), { recursive: true }); writeFileSync(p, JSON.stringify(v, null, 2)); };
export const exists = existsSync;

// Playwright is preinstalled globally on the runner (CommonJS); load it without a local install.
const globalModules = process.env.NODE_PATH?.split(':')[0] || execSync('npm root -g', { encoding: 'utf8' }).trim();
export const playwright = createRequire(`${globalModules}/`)('playwright') as typeof import('playwright');

export async function http(method: string, url: string, body?: unknown, headers: Record<string, string> = {}) {
  const r = await fetch(url, {
    method, redirect: 'manual',
    headers: { ...(body !== undefined ? { 'content-type': 'application/json' } : {}), ...headers },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let json: any;
  try { json = text ? JSON.parse(text) : {}; } catch { json = { raw: text.slice(0, 500) }; }
  return { status: r.status, body: json, headers: r.headers };
}

// RFC 6238 TOTP (SHA-1, 6 digits, 30 s), as authenticator apps compute it.
export function totp(secretBase32: string, at = Date.now()) {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const c of secretBase32.replace(/=+$/, '').toUpperCase()) bits += alphabet.indexOf(c).toString(2).padStart(5, '0');
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const ctr = Buffer.alloc(8);
  ctr.writeBigUInt64BE(BigInt(Math.floor(at / 30000)));
  const h = createHmac('sha1', key).update(ctr).digest();
  const o = h[h.length - 1] & 15;
  return String((h.readUInt32BE(o) & 0x7fffffff) % 1e6).padStart(6, '0');
}

// TOTP codes, read only at the start of a fresh step. A code read near the end of its 30 s step can reach Zitadel in
// the next one, and Zitadel refuses a code of a step already used for that secret (no replay). So a code comes from
// a step this secret has not used yet, with at least TOTP_MARGIN_MS of it left; otherwise wait for the next step.
export const TOTP_STEP_MS = 30000;
export const TOTP_MARGIN_MS = 20000;
const usedStep = new Map<string, number>();   // secret -> last step a code was read for (this process)
const stepOf = (t: number) => Math.floor(t / TOTP_STEP_MS);
export async function freshTotp(secret: string) {
  const now = Date.now();
  const left = TOTP_STEP_MS - (now % TOTP_STEP_MS);
  if (usedStep.get(secret) === stepOf(now) || left < TOTP_MARGIN_MS) await new Promise((r) => setTimeout(r, left + 300));
  const step = stepOf(Date.now());
  usedStep.set(secret, step);
  return totp(secret, step * TOTP_STEP_MS);
}
