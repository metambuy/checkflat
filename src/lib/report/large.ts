// The question before a report that may need more memory than the phone has (Sprint 8a, D-034). It
// warns and never blocks: a failed estimate, or a desktop (its limit is not known), generates at once.
// Pure, so it is unit-tested; the dialog is in `ReportCard.svelte`.
import type { FractionCount, ReportEstimate } from "../api";

/** The estimate to warn about, or null to generate without a question. */
export async function largeReport(deps: { isAndroid: () => Promise<boolean>; estimate: () => Promise<ReportEstimate>; warn: (e: unknown) => void }): Promise<ReportEstimate | null> {
  try {
    if (!(await deps.isAndroid())) return null;
    const e = await deps.estimate();
    return e.over ? e : null;
  } catch (e) {
    deps.warn(e);
    return null;
  }
}

/** The question's text: it suggests leaving fractions out only when the selection has more than one with something to print. */
export function largeReportKey(summary: FractionCount[], selected: ReadonlySet<string>): "report.large" | "report.large_split" {
  return summary.filter((f) => selected.has(f.code) && f.count + f.closed > 0).length > 1 ? "report.large_split" : "report.large";
}
