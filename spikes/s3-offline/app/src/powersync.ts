import { PowerSyncDatabase } from '@powersync/react-native';
import { AppSchema } from './schema.generated';
import { config } from './config';
import { createConnector } from '../../shared/connector';

// op-sqlite is the default driver of @powersync/react-native 2.x (needs a dev build).
export const db = new PowerSyncDatabase({ schema: AppSchema, database: { dbFilename: 'ap-s3.db' } });

async function devToken(): Promise<string | null> {
  // Dev only: the stub API signs a token for a seeded user. Production gets it from the sign-in flow.
  const res = await fetch(`${config.apiUrl}/dev/token`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ sub: config.devSub, tid: config.devTid }),
  });
  if (res.status === 401 || res.status === 403) return null;
  if (!res.ok) throw new Error(`token: ${res.status}`);
  return ((await res.json()) as { token: string }).token;
}

const connector = createConnector({ powersyncUrl: config.powersyncUrl, apiUrl: config.apiUrl, getToken: devToken });

export async function connect(): Promise<void> {
  await db.init();
  await db.connect(connector);
}

// Called when the issuer refuses credentials (revoked user): stop syncing and wipe local data.
export async function signOutAndClear(): Promise<void> {
  await db.disconnectAndClear();
}
