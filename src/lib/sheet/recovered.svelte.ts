// Camera photos that belong to no open form (D-036): taken while Android had closed the app, or left by a
// camera that ended as "cancelled" with a photo in its file. They are shown on
// every screen (RecoveredPhotoBar) and offered in each observation sheet, one at a time; nothing adds
// one without an answer. Until the answer the original stays pending in the plugin, so a photo not
// placed today is offered again at the next start.
import { api, type StagedPhoto } from "../api";
import { forgetCapture, pendingCaptures, stagePath } from "../photoSource";
import { toOffer, type PendingCapture } from "./draft";

export interface RecoveredPhoto {
  /** The original, as the plugin knows it. */
  path: string;
  /** Its processed copy: what the thumbnail shows and what an observation takes. */
  photo: StagedPhoto;
}

let waiting = $state<RecoveredPhoto[]>([]);
/** Offered since the app started, answered or not: never a second time, also while its original is still being forgotten. */
const seen = new Set<string>();

/** The photo to ask about: the oldest one, except the paths in `declined`. */
export const recoveredPhoto = (declined: string[] = []): RecoveredPhoto | null => waiting.find((r) => !declined.includes(r.path)) ?? null;

/** One that cannot be read is not offered, and stays pending for a later start. */
export async function offerRecovered(captures: PendingCapture[]): Promise<void> {
  for (const c of captures) {
    if (seen.has(c.path)) continue;
    seen.add(c.path);
    try {
      const photo = await stagePath(c.path);
      waiting = [...waiting, { path: c.path, photo }];
    } catch (e) {
      seen.delete(c.path);
      console.warn("[recovery] a waiting photo could not be processed", e);
    }
  }
}

/** The camera ended without a photo for its form: offer what it may have left. */
export async function offerLeftByCamera(): Promise<void> {
  await offerRecovered(toOffer(await pendingCaptures(), seen));
}

/** The user answered: it is no longer offered. The caller settles the original. */
export function takeRecovered(r: RecoveredPhoto): void {
  waiting = waiting.filter((x) => x.path !== r.path);
}

export async function deleteRecovered(r: RecoveredPhoto): Promise<void> {
  takeRecovered(r);
  await forgetCapture(r.path);
  await api.discardStagedPhoto(r.photo.token);
}
