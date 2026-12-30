// Where photos come from. Android: the camera-capture plugin (system camera, system Photo Picker)
// leaves a file in the app cache and the core processes it (`stage_photo`). Windows: the gallery
// is a file picker and there is no camera. A cancelled camera or picker resolves without a path
// (null) and is not an error.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, deviceTimeZone, utcOffsetMin, type StagedPhoto } from "./api";
import { devlog } from "./devlog";
import { pluginError } from "./pluginError";
import { isAndroid } from "./platform";
import type { PendingCapture } from "./sheet/draft";

const since = (t0: number) => Math.round(performance.now() - t0);
const why = (e: unknown) => String((e as { message?: unknown } | null)?.message ?? e);

/**
 * A camera or picker call with the time it took in dev.log (spike builds), so a slow "Preparing
 * photo…" can be told apart afterwards: camera/picker side here (and `adb logcat -s CheckflatPick`
 * for the plugin's own lines), core side in `stagePath` (D-026, D-027).
 */
async function timed(kind: "camera" | "pick", get: () => Promise<string | null>): Promise<string | null> {
  const t0 = performance.now();
  try {
    const path = await get();
    devlog(`${kind}: ${path ? "path" : "no path (cancelled)"} after ${since(t0)} ms`);
    return path;
  } catch (e) {
    devlog(`${kind}: failed after ${since(t0)} ms: ${why(e)}`);
    // A rejection the app has a message for keeps its code; any other shows the generic error and
    // its detail stays in dev.log (pluginError.ts).
    throw pluginError(e, devlog);
  }
}

async function pathFrom(command: "capture" | "pick_image", args?: Record<string, unknown>): Promise<string | null> {
  const r = await invoke<{ path?: string | null }>(`plugin:camera-capture|${command}`, args);
  return r.path ? r.path : null;
}

/**
 * System camera app → path of the captured file, or null when cancelled. `form` is the open sheet's id:
 * if Android closes the app before the photo is stored there, it goes back to that sheet only
 * (sheet/draft.ts). The caller forgets it (`forgetCapture`) once it is stored.
 */
export const capturePath = (form: string) => timed("camera", () => pathFrom("capture", { form }));

/** Formats the core can decode. HEIC is not offered on desktop: only the Android plugin converts it (D-022). */
const DESKTOP_IMAGE_EXTENSIONS = ["jpg", "jpeg", "png", "webp"];

async function pickFile(): Promise<string | null> {
  const f = await open({ multiple: false, directory: false, filters: [{ name: "Images", extensions: DESKTOP_IMAGE_EXTENSIONS }] });
  return typeof f === "string" && f ? f : null;
}

/**
 * Gallery: the system Photo Picker on Android (path of the picked file, HEIC already converted),
 * a file picker on desktop. null when cancelled.
 */
export const pickPath = (): Promise<string | null> => timed("pick", async () => ((await isAndroid()) ? pathFrom("pick_image") : pickFile()));

/** Camera photos no form has stored (see the plugin), oldest first, until `forgetCapture`. */
export const pendingCaptures = () => invoke<{ captures: PendingCapture[] }>("plugin:camera-capture|pending_captures").then((r) => r.captures);
/** The photo is stored with an observation, or was given up: it is not offered again and its original goes. */
export const forgetCapture = (path: string) => invoke<void>("plugin:camera-capture|forget_capture", { path });

/** Process a file from the plugin: orientation, ≤ 1600 px JPEG, capture time. */
export async function stagePath(path: string): Promise<StagedPhoto> {
  const t0 = performance.now();
  try {
    const staged = await api.stagePhoto(path, deviceTimeZone(), utcOffsetMin());
    devlog(`stage: done in ${since(t0)} ms`);
    return staged;
  } catch (e) {
    devlog(`stage: failed after ${since(t0)} ms: ${why(e)}`);
    throw e;
  }
}

export const captureStagedPhoto = async (): Promise<StagedPhoto | null> => {
  const p = await capturePath("");
  if (!p) return null;
  const photo = await stagePath(p);
  await forgetCapture(p); // a test screen: it belongs to no form, and must not be offered to one
  return photo;
};
export const pickStagedPhoto = async (): Promise<StagedPhoto | null> => {
  const p = await pickPath();
  return p ? stagePath(p) : null;
};
