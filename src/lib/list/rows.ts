// Observation list (M7) as pure functions: the fraction filter and its chips, the one-line
// description, and the routes in and out of the list. Unit-tested.
import type { ObservationsScreen, Screen, StatusFilter } from "../routes";

/** The list of a project, opened from the project screen (`fromPlanId` null) or from a plan. */
export function listRoute(
  projectId: string,
  fromPlanId: string | null = null,
  filter: string | null = null,
  scrollTop = 0,
  status: StatusFilter = "open",
): ObservationsScreen {
  return { name: "observations", projectId, from: fromPlanId ? { planId: fromPlanId } : null, filter, scrollTop, status };
}

/**
 * The plan screen for a tapped row: it selects and centres the row's pin, and its Back returns to
 * this list with the filters and scroll position it has now.
 */
export function planFromList(list: ObservationsScreen, row: { id: string; planId: string }, filter: string | null, scrollTop: number, status: StatusFilter = list.status): Screen {
  return { name: "plan", projectId: list.projectId, planId: row.planId, focusId: row.id, from: { ...list, filter, scrollTop, status } };
}

/**
 * The rows of one status (D-032): `open` (not resolved), `resolved`, or `new` = created in the
 * visit `visitId` (the open one, else the latest), whether still open or already resolved there.
 * With no visit nothing is new.
 */
export function statusRows<T extends { resolvedAt: string | null; createdVisitId: string | null }>(rows: T[], status: StatusFilter, visitId: string | null): T[] {
  switch (status) {
    case "open": return rows.filter((r) => r.resolvedAt === null);
    case "resolved": return rows.filter((r) => r.resolvedAt !== null);
    case "new": return visitId === null ? [] : rows.filter((r) => r.createdVisitId === visitId);
  }
}

/**
 * What a row offers (D-033): Resolve while open; Reopen, at once, when the open visit resolved it (an
 * undo); and for one resolved in an earlier visit, or with no visit open, `reopen_earlier`: the same
 * button, but it asks first and goes through the visit gate (the problem came back). Open or
 * closed is `resolvedAt` alone: an observation a later visit reopened keeps `resolvedVisitId` and is
 * open (`resolve`), whatever visit is open now.
 */
export type RowAction = "resolve" | "reopen" | "reopen_earlier";
export function rowAction(row: { resolvedAt: string | null; resolvedVisitId: string | null }, openVisitId: string | null): RowAction {
  if (row.resolvedAt === null) return "resolve";
  return openVisitId !== null && row.resolvedVisitId === openVisitId ? "reopen" : "reopen_earlier";
}

/** The visit that had closed an observation a later visit reopened (null for any other observation): "reopened · resolved in Visit N". */
export function reopenedFrom(row: { resolvedAt: string | null; resolvedVisitNumber: number | null }): number | null {
  return row.resolvedAt === null ? row.resolvedVisitNumber : null;
}

/** The status tabs with their counts, in the order they are shown. */
export function statusCounts(rows: { resolvedAt: string | null; createdVisitId: string | null }[], visitId: string | null): Record<StatusFilter, number> {
  return {
    open: statusRows(rows, "open", visitId).length,
    resolved: statusRows(rows, "resolved", visitId).length,
    new: statusRows(rows, "new", visitId).length,
  };
}

/** The rows of one fraction; `null` = all; `""` = the rows without a fraction (D-030). */
export function filterRows<T extends { fraction: string }>(rows: T[], fraction: string | null): T[] {
  return fraction === null ? rows : rows.filter((r) => r.fraction === fraction);
}

/**
 * The filter chips: `""` ("Sem fração") first when rows without a fraction exist (D-030; the
 * Fractions section opens the list filtered to it), then the project's fraction list, then any code
 * the rows carry that the list lacks (a deleted fraction keeps its observations).
 */
export function fractionChips(listed: string[], rows: { fraction: string }[]): string[] {
  const out = [...listed];
  for (const r of rows) if (r.fraction !== "" && !out.includes(r.fraction)) out.push(r.fraction);
  return rows.some((r) => r.fraction === "") ? ["", ...out] : out;
}

/**
 * The photos whose list thumbnail still has to be made, in list order (top rows first) and in
 * batches of `size`: the list asks for one batch at a time, so the rows show at once with
 * placeholders and the thumbnails appear as they are made. Rows without a photo or with a
 * thumbnail already are not asked for.
 */
export function thumbBatches(rows: { photoId: string | null; thumbPath: string | null }[], size = 4): string[][] {
  const ids = rows.flatMap((r) => (r.photoId !== null && r.thumbPath === null ? [r.photoId] : []));
  const batches: string[][] = [];
  for (let i = 0; i < ids.length; i += size) batches.push(ids.slice(i, i + size));
  return batches;
}

/** The rows with the thumbnails that arrived (the same array when none did). */
export function withThumbs<T extends { photoId: string | null; thumbPath: string | null }>(rows: T[], ready: { photoId: string; path: string }[]): T[] {
  if (ready.length === 0) return rows;
  const paths = new Map(ready.map((t) => [t.photoId, t.path]));
  return rows.map((r) => (r.photoId !== null && paths.has(r.photoId) ? { ...r, thumbPath: paths.get(r.photoId)! } : r));
}

/** The description on one line: whitespace collapsed, cut after `max` characters with an ellipsis. */
export function descriptionStart(text: string, max = 80): string {
  const flat = text.replace(/\s+/g, " ").trim();
  const chars = Array.from(flat);
  return chars.length <= max ? flat : chars.slice(0, max - 1).join("").trimEnd() + "…";
}
