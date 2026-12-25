// Files in a browser (ADR 031, files step 9): the build the harness and the web export run. The browser's own picker
// chooses a file, and a download is saved under its name. The device build is files-io.ts (system picker, share sheet).
export type Picked = { data: Uint8Array<ArrayBuffer>; name: string };

/** One file chosen in the browser's picker; null when the picker closes without one. */
export function pickFile(): Promise<Picked | null> {
  return new Promise((done, fail) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.addEventListener('change', () => {
      const f = input.files?.[0];
      if (!f) return done(null);
      f.arrayBuffer().then((b) => done({ data: new Uint8Array(b), name: f.name }), fail);
    });
    input.addEventListener('cancel', () => done(null));
    input.click();
  });
}

/** Saves downloaded bytes under the file's name. */
export async function shareFile(blob: Blob, name: string): Promise<void> {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
