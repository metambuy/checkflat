// Reopening a resolved observation (Sprint 7d, D-033), as one flow shared by the list and the plan.
// In the visit that resolved it, Reopen is an undo and acts at once. For one resolved in an earlier
// visit (or with no visit open) the problem came back: the app asks first, then goes through the
// visit gate (which starts a visit when none is open, or asks about an old one), and only then
// reopens. Cancelling the question or the gate changes nothing. Pure, so it is unit-tested; the
// dialogs are `ReopenAsk.svelte` and `VisitGate.svelte`.
import type { RowAction } from "../list/rows";

export interface ReopenSteps {
  /** The question; false when cancelled. */
  confirm: () => Promise<boolean>;
  /** The visit gate: runs `go` only if there is a visit to reopen in. */
  gate: (go: () => Promise<void>) => Promise<void>;
  /** The reopening itself. */
  reopen: () => Promise<void>;
}

export type ReopenOutcome = "reopened" | "cancelled";

export async function reopenFlow(action: Exclude<RowAction, "resolve">, steps: ReopenSteps): Promise<ReopenOutcome> {
  if (action === "reopen") {
    await steps.reopen();
    return "reopened";
  }
  if (!(await steps.confirm())) return "cancelled";
  let done = false;
  await steps.gate(async () => {
    await steps.reopen();
    done = true;
  });
  return done ? "reopened" : "cancelled";
}
