// The delete confirmation for a pin (Sprint 7b, D-031). Until a report includes its sequence a
// number is provisional, and deleting one moves the later numbers of that sequence down by one; the
// question says so, naming the first observation that moves and its ref after the delete (under
// per-project numbering it keeps its own fraction, so that is not the deleted ref). Deleting the
// last provisional number gives the number back to the sequence (not the ref: that depends on the
// next observation's fraction). In a frozen sequence the number is never reused and nothing else
// changes. Pure, unit-tested.
import type { DeleteEffect } from "../api";

export type DeleteMessageKey = "pin.delete_confirm" | "pin.delete_shift" | "pin.delete_shift_one" | "pin.delete_last";

export function deleteMessage(e: DeleteEffect): { key: DeleteMessageKey; params: Record<string, string | number> } {
  if (!e.provisional) return { key: "pin.delete_confirm", params: { ref: e.ref } };
  if (e.nextRef !== null && e.nextNewRef !== null && e.after > 0) {
    return { key: e.after === 1 ? "pin.delete_shift_one" : "pin.delete_shift", params: { ref: e.ref, next: e.nextRef, nextNew: e.nextNewRef, count: e.after } };
  }
  // The last of the sequence: the core always gives the number back then (`reissuedSeq`).
  return { key: "pin.delete_last", params: { ref: e.ref, number: e.reissuedSeq ?? "" } };
}
