// The delete of a confirmed pin on the plan screen (D-031). The pin leaves the screen's list as soon
// as the delete has succeeded, before the re-read that brings the renumbered labels: if that re-read
// fails, the error shows but the deleted pin is never drawn or listed again (review of PR 12,
// finding 3). A failed delete changes nothing on screen. Pure, unit-tested.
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
