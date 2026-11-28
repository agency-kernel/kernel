import type { IncomingMessage, ServerResponse } from 'node:http';
import { createHmac, timingSafeEqual } from 'node:crypto';

export const esc = (s: unknown) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
export const cookies = (req: IncomingMessage): Record<string, string> => Object.fromEntries((req.headers.cookie ?? '').split(';')
  .map((p) => p.trim().split('=')).filter((p) => p[0]).map(([k, ...v]) => [k, decodeURIComponent(v.join('='))]));
export const host = (req: IncomingMessage) => (req.headers.host ?? '').split(':')[0].toLowerCase();

export async function readForm(req: IncomingMessage, max = 64 * 1024): Promise<Record<string, string>> {
  let s = '';
  for await (const ch of req) { s += ch; if (s.length > max) throw new Error('body too large'); }
  const ct = String(req.headers['content-type'] ?? '');
  if (ct.startsWith('application/json')) return s ? JSON.parse(s) : {};
  return Object.fromEntries(new URLSearchParams(s));
}

export const safeEqual = (a: string, b: string) => {
  const x = Buffer.from(a), y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x, y);
};
export const hmac = (key: string, data: string) => createHmac('sha256', key).update(data).digest('base64url');

export function send(res: ServerResponse, status: number, body: string | object, headers: Record<string, string | string[]> = {}) {
  const html = typeof body === 'string';
  res.writeHead(status, { 'content-type': html ? 'text/html; charset=utf-8' : 'application/json', 'cache-control': 'no-store', ...headers });
  res.end(html ? body : JSON.stringify(body));
}
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
