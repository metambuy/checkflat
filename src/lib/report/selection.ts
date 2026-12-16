// Which fractions a report includes (D-030), as pure functions over the project screen's Fractions
// summary (`""` = observations without a fraction). The card keeps a set of codes; "all selected" is
// sent to the backend as `null` ("all fractions", also the ones added later), anything else as the
// list. A project without fraction codes has nothing to choose: the selector is not shown and the
// report is "all".
import type { FractionCount } from "../api";

/** Whether the project has a fraction code to choose from (a lone "no fraction" row is not one). */
export function hasChoice(summary: FractionCount[]): boolean {
  return summary.some((f) => f.code !== "");
}

/** Every code of the summary, in its order. */
export function allCodes(summary: FractionCount[]): Set<string> {
  return new Set(summary.map((f) => f.code));
}

function isAll(summary: FractionCount[], selected: ReadonlySet<string>): boolean {
  return summary.every((f) => selected.has(f.code));
}

/**
 * A chip was tapped. With everything selected a tap narrows the selection to that fraction (the
 * way to pick one apartment); otherwise it toggles that fraction in or out. Taking the last one
 * out leaves nothing selected (Generate is then disabled).
 */
export function toggle(summary: FractionCount[], selected: ReadonlySet<string>, code: string): Set<string> {
  if (isAll(summary, selected) && summary.length > 1) return new Set([code]);
  const next = new Set(selected);
  if (!next.delete(code)) next.add(code);
  return next;
}

/**
 * The selection after the summary was read again: codes that are gone are dropped; codes that were
 * not there before are selected (a fraction added since is part of the default "all"); with no
 * earlier summary (`before` is null) everything is selected.
 */
export function sync(summary: FractionCount[], selected: ReadonlySet<string>, before: string[] | null): Set<string> {
  if (before === null) return allCodes(summary);
  const next = new Set<string>();
  for (const f of summary) if (selected.has(f.code) || !before.includes(f.code)) next.add(f.code);
  return next;
}

/** What `generate_report` takes: `null` for all fractions, else the chosen codes in the summary's order. */
export function selectionArg(summary: FractionCount[], selected: ReadonlySet<string>): string[] | null {
  if (!hasChoice(summary) || isAll(summary, selected)) return null;
  return summary.filter((f) => selected.has(f.code)).map((f) => f.code);
}

/** Whether Generate may be pressed: always without a choice, else with at least one fraction. */
export function canGenerate(summary: FractionCount[], selected: ReadonlySet<string>): boolean {
  return !hasChoice(summary) || summary.some((f) => selected.has(f.code));
}

/** The open observations the selection covers. */
export function selectedCount(summary: FractionCount[], selected: ReadonlySet<string>): number {
  return summary.filter((f) => selected.has(f.code)).reduce((n, f) => n + f.count, 0);
}

/** The closed observations the selection covers (their own section of the report, D-032). */
export function selectedClosed(summary: FractionCount[], selected: ReadonlySet<string>): number {
  return summary.filter((f) => selected.has(f.code)).reduce((n, f) => n + f.closed, 0);
}
