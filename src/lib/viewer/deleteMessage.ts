// The delete confirmation for a pin (Sprint 7b, D-031). Until a report includes its sequence a
// number is provisional, and deleting one moves the later numbers of that sequence down by one; the
// question says so, naming the first observation that moves and its ref after the delete (under
// per-project numbering it keeps its own fraction, so that is not the deleted ref). In a frozen sequence the number is never
// reused and nothing else changes. Pure, unit-tested.
import type { DeleteEffect } from "../api";

export type DeleteMessageKey = "pin.delete_confirm" | "pin.delete_shift" | "pin.delete_shift_one" | "pin.delete_last";

export function deleteMessage(e: DeleteEffect): { key: DeleteMessageKey; params: Record<string, string | number> } {
  if (!e.provisional) return { key: "pin.delete_confirm", params: { ref: e.ref } };
  if (e.after === 0 || e.nextRef === null || e.nextNewRef === null) return { key: "pin.delete_last", params: { ref: e.ref } };
  return { key: e.after === 1 ? "pin.delete_shift_one" : "pin.delete_shift", params: { ref: e.ref, next: e.nextRef, nextNew: e.nextNewRef, count: e.after } };
}
