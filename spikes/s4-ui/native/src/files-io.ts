// Files on the device (ADR 031, files step 9): the system picker to choose one, the share sheet to hand one on. No
// storage or photo permission is asked. The picker gives the app a copy in its cache, which is read, then deleted. A
// download is written to the cache, handed to the share sheet (save to Files, open in an app), then deleted. The
// server decides every call, as on the web. The browser build (the harness, the web export) is files-io.web.ts.
import { getDocumentAsync } from 'expo-document-picker';
import { File, Paths } from 'expo-file-system';
import { shareAsync } from 'expo-sharing';
import { cacheName } from './blocks/records/logic.ts';

export type Picked = { data: Uint8Array<ArrayBuffer>; name: string };

/** One file chosen in the system picker, read from the app's cached copy (deleted once read); null when cancelled. */
export async function pickFile(): Promise<Picked | null> {
  const r = await getDocumentAsync({ copyToCacheDirectory: true, multiple: false });
  const a = r.canceled ? undefined : r.assets[0];
  if (!a) return null;
  const copy = new File(a.uri);
  try {
    return { data: await copy.bytes(), name: a.name };
  } finally {
    if (copy.exists) copy.delete();
  }
}

/** Hands downloaded bytes to the share sheet, from a copy in the app's cache that is deleted once the sheet closes. */
export async function shareFile(blob: Blob, name: string): Promise<void> {
  const f = new File(Paths.cache, cacheName(name));
  try {
    f.write(await base64Of(blob), { encoding: 'base64' });
    await shareAsync(f.uri, { mimeType: blob.type || undefined, dialogTitle: name });
  } finally {
    if (f.exists) f.delete();
  }
}

/** A blob's bytes as base64, through the FileReader React Native implements (its Blob has no arrayBuffer()). */
function base64Of(blob: Blob): Promise<string> {
  return new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result).replace(/^data:[^,]*,/, ''));
    r.onerror = () => fail(r.error);
    r.readAsDataURL(blob);
  });
}
