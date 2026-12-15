// Which text explains a locked numbering scope in the project settings (D-031). Before any sequence
// is frozen the lock is temporary: deleting every observation returns the counters to 1 and frees
// the scope. Once one is frozen (a report included it, or migration 3 froze numbers that may be in
// reports already sent) the lock is for good. Review of PR 12, finding 4. Pure, unit-tested.
import type { Project } from "./api";

export type ScopeLockKey = "settings.scope_locked" | "settings.scope_locked_provisional";

export function scopeLockKey(p: Pick<Project, "numbersFrozen">): ScopeLockKey {
  return p.numbersFrozen ? "settings.scope_locked" : "settings.scope_locked_provisional";
}
