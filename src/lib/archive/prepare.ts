// "A preparar as plantas": an imported project comes without its tile caches, and without them the
// report prints "plan not prepared". The project screen on the computer brings every incomplete plan up
// to date, one after another (Sprint 8b, D-035). Pure, so it is unit-tested; the generator is
// `viewer/tiles.ts`, which resumes after the last finished level.
export interface PrepareProgress {
  /** 1-based, among the plans that needed work. */
  index: number;
  total: number;
  percent: number;
}

export interface PrepareDeps<P> {
  /** Whether the plan's tiles are all on disk. */
  complete: (plan: P) => Promise<boolean>;
  prepare: (plan: P, onPercent: (percent: number) => void) => Promise<unknown>;
  onProgress: (p: PrepareProgress) => void;
  /** The screen was left: stop, to go on the next time. */
  cancelled: () => boolean;
}

/** Prepares the incomplete plans; returns those that failed (a report is still possible without them). */
export async function preparePlans<P>(plans: readonly P[], deps: PrepareDeps<P>): Promise<P[]> {
  const failed: P[] = [];
  const todo: P[] = [];
  for (const plan of plans) {
    try {
      if (!(await deps.complete(plan))) todo.push(plan);
    } catch {
      failed.push(plan);
    }
  }
  for (const [i, plan] of todo.entries()) {
    if (deps.cancelled()) break;
    const at = (percent: number) => deps.onProgress({ index: i + 1, total: todo.length, percent });
    at(0);
    try {
      await deps.prepare(plan, at);
    } catch {
      if (!deps.cancelled()) failed.push(plan);
    }
  }
  return failed;
}
