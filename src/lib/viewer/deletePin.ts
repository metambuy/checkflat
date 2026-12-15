// The delete of a confirmed pin on the plan screen (D-031). The pin leaves the screen's list as soon
// as the delete has succeeded, before the re-read that brings the renumbered labels: if that re-read
// fails, the error shows but the deleted pin is never drawn or listed again (review of PR 12,
// finding 3). A failed delete changes nothing on screen. Before that, the confirmation opens only if
// the pin the trash icon was tapped for is still the selected one when its effect arrives
// (finding 5), and nothing else was started on it meanwhile: the pin bar's Edit and Move stay
// usable while the effect is read, and a dialog over an edit sheet or a move would delete the pin
// under it (cloud review of PR 12). Pure, unit-tested.
import { saveThenRefresh } from "../sheet/flow.ts";

export interface DeletePinFlow<P extends { id: string }> {
  /** The delete itself (`delete_pin`). */
  remove: () => Promise<void>;
  /** Re-reads the plan's pins (`list_pins`). */
  reread: () => Promise<P[]>;
  /** Replaces the screen's pins. */
  setPins: (update: (pins: P[]) => P[]) => void;
  /** The delete succeeded (e.g. clear the selection); called after the pin left the list. */
  onDeleted: () => void;
  onError: (e: unknown) => void;
}

/** Returns whether the delete itself succeeded. */
export function deletePinThenRefresh<P extends { id: string }>(id: string, f: DeletePinFlow<P>): Promise<boolean> {
  return saveThenRefresh({
    save: f.remove,
    onSaved: () => {
      f.setPins((pins) => pins.filter((p) => p.id !== id));
      f.onDeleted();
    },
    refresh: async () => {
      const fresh = await f.reread();
      f.setPins(() => fresh);
    },
    onSaveError: f.onError,
    onRefreshError: f.onError,
  });
}

export interface AskDeleteFlow<E> {
  /** What the delete would do (`pin_delete_effect`). */
  effect: () => Promise<E>;
  /** The pin selected now. */
  selectedId: () => string | null;
  /** Nothing was started on the screen meanwhile (`nothingStarted`). */
  idle: () => boolean;
  /** Opens the confirmation. */
  open: (effect: E) => void;
  onError: (e: unknown) => void;
}

/** What the plan screen has going on, for `askDelete`'s `idle`. */
export interface ScreenActivity {
  /** An observation sheet (new or edit) is open. */
  sheetOpen: boolean;
  /** The id of a pin being moved, if any. */
  moving: string | null;
  /** A save (new observation, edit or move) is running. */
  saving: boolean;
}

export function nothingStarted(s: ScreenActivity): boolean {
  return !s.sheetOpen && s.moving === null && !s.saving;
}

/** Returns whether the confirmation opened: not when, while the effect was being read, the user
 * selected another pin (or none), opened a sheet, started a move or a save is running. */
export async function askDelete<E>(id: string, f: AskDeleteFlow<E>): Promise<boolean> {
  let effect: E;
  try {
    effect = await f.effect();
  } catch (e) {
    f.onError(e);
    return false;
  }
  if (f.selectedId() !== id || !f.idle()) return false;
  f.open(effect);
  return true;
}
