// UUIDv7 (RFC 9562): 48-bit unix ms timestamp, version 7, variant 10, random rest. Client-generated ids for
// offline inserts. Needs crypto.getRandomValues (Node >= 19; React Native via a polyfill such as expo-crypto).
let lastMs = 0;
let seq = 0;

export function uuidv7(now = Date.now()): string {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  // Monotonic within one millisecond: a 12-bit counter in rand_a keeps ids from one device in insert order.
  if (now === lastMs) seq = (seq + 1) & 0xfff;
  else {
    lastMs = now;
    seq = 0;
  }
  const ms = BigInt(now);
  for (let i = 0; i < 6; i++) b[i] = Number((ms >> BigInt(8 * (5 - i))) & 0xffn);
  b[6] = 0x70 | (seq >> 8);
  b[7] = seq & 0xff;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
