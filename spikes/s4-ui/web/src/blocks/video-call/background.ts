// What is behind the person in a call (row k-call-controls, gap G-TRI-VBG-1): nothing, a blur, or one of the
// agency's pictures. The person's camera goes through LiveKit's background processor (`@livekit/track-processors`),
// which cuts the person out with MediaPipe's person segmentation; the wasm and the model come from the app's own
// files (`mediapipe/`, copied by web/vite.config.ts), never from elsewhere. The processor's code is loaded only in a
// call that gives the person the control, and the wasm and the model only once they choose a background. The
// pictures are the brand's (the theme's `assets.backgrounds`, in `brand.json`), offered only as `video.backgrounds`
// names them.

/** What is behind the person: nothing, a blur, or the agency's picture of that name. */
export type Backdrop = { kind: 'none' } | { kind: 'blur' } | { kind: 'picture'; name: string };
export const NO_BACKDROP: Backdrop = { kind: 'none' };
/** How strongly the background is blurred (LiveKit's own default). */
export const BLUR_RADIUS = 10;

/** The pictures offered: the names the join answer gives that the brand has a file for, in the answer's order. */
export function offered(names: readonly string[], files: Readonly<Record<string, string>> | undefined): string[] {
  return names.filter((n, i) => names.indexOf(n) === i && typeof files?.[n] === 'string');
}

/** A backdrop as the controls' list names it, and back (an unknown value is none). */
export function backdropValue(b: Backdrop): string {
  return b.kind === 'picture' ? `picture:${b.name}` : b.kind;
}
export function backdropOf(value: string): Backdrop {
  if (value === 'blur') return { kind: 'blur' };
  if (value.startsWith('picture:') && value.length > 8) return { kind: 'picture', name: value.slice(8) };
  return NO_BACKDROP;
}

/** The processor's mode for a backdrop; a picture without a file is no backdrop (`disabled`). */
export function processorMode(b: Backdrop, files: Readonly<Record<string, string>> | undefined, base: string) {
  if (b.kind === 'blur') return { mode: 'background-blur' as const, blurRadius: BLUR_RADIUS };
  const file = b.kind === 'picture' ? files?.[b.name] : undefined;
  if (file) return { mode: 'virtual-background' as const, imagePath: new URL(file, base).href };
  return { mode: 'disabled' as const };
}

/** Where the segmentation's files are, under the app. */
export function assetPaths(base: string) {
  return {
    tasksVisionFileSet: new URL('mediapipe/wasm', base).href,
    modelAssetPath: new URL('mediapipe/selfie_segmentation.tflite', base).href,
  };
}

/** Whether this browser can put a background behind the person (WebGL and a way to process video frames). */
export async function canBackdrop(): Promise<boolean> {
  try {
    const p = await import('@livekit/track-processors');
    return p.supportsBackgroundProcessors();
  } catch {
    return false;
  }
}

const NAME = 'call-background';

/**
 * Puts a backdrop behind the person on their camera track: the processor is made the first time, then switched (no
 * flash between two backgrounds); none stops it. A track that is off is changed too: LiveKit starts the processor
 * again on the new track when the camera comes back on, and after a change of camera.
 */
export async function applyBackdrop(track: any, b: Backdrop, files: Readonly<Record<string, string>> | undefined, base = document.baseURI): Promise<void> {
  if (!track) return;
  const mode = processorMode(b, files, base);
  const current = track.getProcessor?.();
  const ours = current?.name === NAME ? current : null;
  if (mode.mode === 'disabled') {
    if (ours) await track.stopProcessor();
    return;
  }
  if (ours) return void (await ours.switchTo(mode));
  const { BackgroundProcessor } = await import('@livekit/track-processors');
  await track.setProcessor(BackgroundProcessor({ ...mode, assetPaths: assetPaths(base) }, NAME));
}
