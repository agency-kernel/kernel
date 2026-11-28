// UUIDv7 needs crypto.getRandomValues; expo-crypto provides it where the runtime does not.
import { getRandomValues } from 'expo-crypto';

const g = globalThis as { crypto?: { getRandomValues?: unknown } };
if (!g.crypto?.getRandomValues) {
  g.crypto = { ...(g.crypto ?? {}), getRandomValues };
}
