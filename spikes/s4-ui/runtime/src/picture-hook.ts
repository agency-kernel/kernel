// A record's picture (k-person-picture, ADR 031), for both renderers: the image of a file field, read with the
// caller's token and handed over as a data URL. Nothing while there is no picture, while it is on its way, when it is
// not an image the platforms draw, or when its read is refused or fails: the renderer draws the initials instead.
import { useEffect, useState } from 'react';
import { fileOf } from './files.ts';
import type { RecordsApi } from './records.ts';

/** The file types a picture may have (the kernel's own list for a person's picture: png, jpeg, webp). */
export const PICTURE_TYPES: readonly string[] = ['png', 'jpeg', 'jpg', 'webp'];

/** The picture file of `value`, when it is one of [`PICTURE_TYPES`]. */
export function pictureFile(value: unknown) {
  const f = fileOf(value);
  return f && PICTURE_TYPES.includes(f.type.toLowerCase()) ? f : null;
}

/** The data URL of the record's picture in `field`, or null (none, loading, refused or failed). Read again when the
 *  record, the field or the file's digest changes. */
export function usePicture(api: RecordsApi | undefined, entity: string, id: string, field: string | undefined, value: unknown): string | null {
  const file = field ? pictureFile(value) : null;
  const key = file ? `${entity}/${id}/${field}/${file.sha256}` : '';
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  useEffect(() => {
    if (!key || !api || !field) return;
    let live = true;
    api
      .getFile(entity, id, field)
      .then(async (r) => {
        if (!r.ok || !live) return;
        const src = await dataUrl(r.blob);
        if (live) setShown({ key, src });
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [key]);
  return shown && shown.key === key ? shown.src : null;
}

function dataUrl(b: Blob): Promise<string> {
  return new Promise((ok, no) => {
    const r = new FileReader();
    r.onload = () => (typeof r.result === 'string' ? ok(r.result) : no(new Error('picture')));
    r.onerror = () => no(r.error);
    r.readAsDataURL(b);
  });
}
