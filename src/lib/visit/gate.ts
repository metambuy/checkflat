// The visit gate (Sprint 7c, D-032, Martín's addition): before "+" starts a new observation and
// before Resolve, the app makes sure there is a visit to put it in, and asks when the open visit is
// not today's. Pure, so the three outcomes are unit-tested; the dialogs are in VisitGate.svelte.

/** What to do before the action: nothing (`ok`), start a visit (`start`) or ask which (`ask`). */
export type GateResult = "ok" | "start" | "ask";

/**
 * - no open visit → `start`: the start dialog (date today, attendees), then the action;
 * - the open visit is dated today → `ok`;
 * - it is dated another day → `ask` "Continue Visit N (dd.mm) or end it and start a new one?",
 *   unless the user already chose to continue that very visit (`continued`, kept until the app
 *   restarts) — asking again at every pin would be a nuisance during a long visit.
 */
export function gate(open: { id: string; date: string } | null, today: string, continued: ReadonlySet<string>): GateResult {
  if (open === null) return "start";
  if (open.date === today || continued.has(open.id)) return "ok";
  return "ask";
}

/** Visits the user chose to continue although they are not dated today; forgotten at app restart. */
export const continuedVisits = new Set<string>();

const two = (n: number) => String(n).padStart(2, "0");

/** The device's local day as `yyyy-mm-dd`. */
export function localToday(now: Date = new Date()): string {
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

/** `yyyy-mm-dd` as `dd.mm` (the question's wording); anything else as it is. */
export function shortDate(date: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  return m ? `${m[3]}.${m[2]}` : date;
}

/** `yyyy-mm-dd` as `dd.mm.yyyy` (the card and the history); anything else as it is. */
export function longDate(date: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  return m ? `${m[3]}.${m[2]}.${m[1]}` : date;
}
