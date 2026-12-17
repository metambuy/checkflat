// The observation sheet's unsaved input, kept in the `setting` table (SQLite: durable and
// synchronous, unlike WebView storage that may not be flushed when Android kills the app) while
// the sheet is open, so a photo taken while the app was killed behind the camera lands in the
// sheet it was meant for. Written on every change (debounced) and immediately before the camera or
// picker opens; cleared whenever the sheet closes (save, cancel, Back, leaving the screen).
import { parseAnnotation, type Annotation } from "../annotate/model.ts";
import type { StagedPhoto } from "../api";

export const DRAFT_KEY = "sheet_draft";
/** Same as the `tmp/` rule for staged files: an older draft has nothing left to recover. */
export const MAX_AGE_MS = 24 * 3600 * 1000;

export interface SheetState {
  fraction: string;
  description: string;
  /** Photos already processed into tmp/ and not saved yet (with the shapes drawn on them). */
  staged: StagedPhoto[];
  /** Stored photos (edit mode) marked for removal. */
  removed: string[];
  /** Stored photos (edit mode) whose shapes were changed, by photo id (null = cleared). */
  annotations: Record<string, Annotation | null>;
}

export interface SheetDraft extends SheetState {
  v: 1;
  mode: "create" | "edit";
  projectId: string;
  planId: string;
  /** Edit mode: the observation being edited. */
  observationId: string | null;
  /** Create mode: the draft pin (0–1). */
  x: number;
  y: number;
  savedAt: number;
}

export const serializeDraft = (d: SheetDraft): string => JSON.stringify(d);

const isStr = (v: unknown): v is string => typeof v === "string";
const isUnit = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v >= 0 && v <= 1;

/** A stored draft, or null when there is none, it is malformed or it is too old. */
export function parseDraft(raw: string | null | undefined, now: number): SheetDraft | null {
  if (!raw) return null;
  let d: Record<string, unknown>;
  try {
    d = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof d !== "object" || d === null || d.v !== 1) return null;
  if (d.mode !== "create" && d.mode !== "edit") return null;
  if (!isStr(d.projectId) || !isStr(d.planId) || !isStr(d.fraction) || !isStr(d.description)) return null;
  if (!isUnit(d.x) || !isUnit(d.y)) return null;
  if (typeof d.savedAt !== "number" || !(now - d.savedAt < MAX_AGE_MS) || d.savedAt > now + 60_000) return null;
  const observationId = d.observationId ?? null;
  if (observationId !== null && !isStr(observationId)) return null;
  if (d.mode === "edit" && observationId === null) return null;
  if (!Array.isArray(d.removed) || !d.removed.every(isStr)) return null;
  if (!Array.isArray(d.staged)) return null;
  // Annotations (Sprint 4) are optional in the draft — an older draft has none — and an invalid
  // one drops the shapes, never the draft: a photo is worth more than what was drawn on it.
  // For a stored photo, `null` is an explicit clear and stays; an edit that does not parse is
  // dropped altogether, so Save leaves what is stored instead of wiping it.
  const staged: StagedPhoto[] = [];
  for (const p of d.staged) {
    if (typeof p !== "object" || p === null || !isStr(p.token) || !isStr(p.path) || !isStr(p.takenAt)) return null;
    staged.push({ token: p.token, path: p.path, takenAt: p.takenAt, annotation: parseAnnotation(p.annotation) });
  }
  const annotations: Record<string, Annotation | null> = {};
  if (d.annotations !== undefined) {
    if (typeof d.annotations !== "object" || d.annotations === null || Array.isArray(d.annotations)) return null;
    for (const [id, a] of Object.entries(d.annotations)) {
      const parsed = a === null ? null : parseAnnotation(a);
      if (a === null || parsed) annotations[id] = parsed;
    }
  }
  return {
    v: 1,
    mode: d.mode,
    projectId: d.projectId,
    planId: d.planId,
    observationId,
    x: d.x,
    y: d.y,
    fraction: d.fraction,
    description: d.description,
    staged,
    removed: d.removed as string[],
    annotations,
    savedAt: d.savedAt,
  };
}

/** What the plan screen does with a restored draft, given the ids of the plan's pins: reopen the create sheet, reopen the edit sheet of a pin that still exists, or nothing (the draft is dropped). */
export function restoreTarget(d: SheetDraft, pinIds: string[]): { sheet: "create" | "edit"; selectedId: string | null } | null {
  if (d.mode === "create") return { sheet: "create", selectedId: null };
  return d.observationId !== null && pinIds.includes(d.observationId) ? { sheet: "edit", selectedId: d.observationId } : null;
}

/** What the plan screen opens for a restored draft: the sheet, the pin to select (edit) and the draft that seeds it. */
export interface Reopen {
  sheet: "create" | "edit";
  selectedId: string | null;
  seed: SheetDraft;
}

/**
 * Reopens the sheet that was open when the app was killed. A create sheet saves into a visit, so it
 * goes `through` the visit gate, which may end cancelled: `open` is then never called. The draft is
 * handed over **only inside `open`**, so a cancelled gate leaves nothing in the screen that could seed
 * a later sheet (D-032, review of `0bea38c`); the stored copy stays for the next start. An edit sheet
 * opens at once. "dropped": nothing to reopen it on (the pin is gone), so the caller clears the stored
 * draft; "asked": the gate decides; "opened": done.
 */
export function reopenSheet(d: SheetDraft, pinIds: string[], through: (go: () => void) => unknown, open: (r: Reopen) => void): "dropped" | "asked" | "opened" {
  const target = restoreTarget(d, pinIds);
  if (!target) return "dropped";
  const r: Reopen = { ...target, seed: d };
  if (target.sheet === "edit") {
    open(r);
    return "opened";
  }
  void through(() => open(r));
  return "asked";
}

/** The draft a sheet of this mode starts from: the restored one, and only for a sheet of its own mode. */
export function sheetSeed(restored: SheetDraft | null, mode: "create" | "edit"): SheetDraft | null {
  return restored?.mode === mode ? restored : null;
}

export interface DraftSaver {
  /** Write soon (coalesces rapid changes). */
  schedule(d: SheetDraft): void;
  /** Write now; resolves when it is stored. */
  flush(d: SheetDraft): Promise<void>;
  /** Forget the draft: cancels a pending write, then stores "". */
  clear(): Promise<void>;
}

/** Debounced, ordered writes: a clear can never be overtaken by an earlier write. */
export function createDraftSaver(put: (raw: string) => Promise<void>, delayMs = 400, onError?: (e: unknown) => void): DraftSaver {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let latest: SheetDraft | null = null;
  let chain: Promise<void> = Promise.resolve();
  // A failed write must not break the chain (later writes still go out), but it must be heard:
  // a draft that is never stored means recovery silently does not work.
  const enqueue = (raw: string) => (chain = chain.then(() => put(raw)).catch((e) => onError?.(e)));
  const cancelTimer = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const write = (): Promise<void> => {
    cancelTimer();
    const d = latest;
    latest = null;
    return d ? enqueue(serializeDraft(d)) : chain;
  };
  return {
    schedule(d) {
      latest = d;
      cancelTimer();
      timer = setTimeout(() => void write(), delayMs);
    },
    flush(d) {
      latest = d;
      return write();
    },
    clear() {
      cancelTimer();
      latest = null;
      return enqueue("");
    },
  };
}

// --- Startup recovery --------------------------------------------------------------------------
// At startup: if the sheet was open when the app died, bring back its input, plus the photo that
// was being taken (a capture that finished while the app was not running).

/** How long startup waits for the plugin's recovered capture before it gives up and starts normally. */
export const RECOVERY_TIMEOUT_MS = 3000;

export interface RecoveryDeps {
  loadRaw: () => Promise<string | null>;
  /** The plugin's recovered capture (a file path), or null. Always drained, so a stale one never lingers. */
  takeCapture: () => Promise<string | null>;
  stage: (path: string) => Promise<StagedPhoto>;
  /** The subset of the tokens whose staged file still exists. */
  existingTokens: (tokens: string[]) => Promise<string[]>;
  /** The draft's plan (and, in edit mode, its observation) still exists. */
  targetExists: (d: SheetDraft) => Promise<boolean>;
  clear: () => Promise<void>;
  now: () => number;
  /** Where "recovery skipped" is reported (default: console.warn). */
  warn?: (message: string) => void;
  /** Override of {@link RECOVERY_TIMEOUT_MS} (tests). */
  takeCaptureTimeoutMs?: number;
}

/** The draft to restore (with the recovered capture added to its photos), or null. */
export async function recoverDraft(deps: RecoveryDeps): Promise<SheetDraft | null> {
  const raw = await deps.loadRaw();
  const draft = parseDraft(raw, deps.now());
  // The plugin call must never hold startup hostage (a hung plugin, a dead bridge): past the
  // timeout recovery is skipped and the app starts normally. The stored draft stays, so a later
  // start can still restore it.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const outcome = await Promise.race([
    Promise.resolve()
      .then(() => deps.takeCapture())
      .then(
        (path) => ({ path }),
        () => ({ path: null }), // no plugin (desktop) or it failed: nothing recovered
      ),
    new Promise<"timeout">((resolve) => {
      timer = setTimeout(() => resolve("timeout"), deps.takeCaptureTimeoutMs ?? RECOVERY_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
  if (outcome === "timeout") {
    (deps.warn ?? console.warn)(`[recovery] the plugin did not answer within ${deps.takeCaptureTimeoutMs ?? RECOVERY_TIMEOUT_MS} ms; recovery skipped`);
    return null;
  }
  const captured: string | null = outcome.path;
  if (!draft) {
    if (raw) await deps.clear(); // malformed or expired
    return null;
  }
  if (!(await deps.targetExists(draft))) {
    await deps.clear();
    return null;
  }
  let staged = draft.staged;
  if (captured) {
    try {
      staged = [...staged, await deps.stage(captured)];
    } catch (e) {
      console.warn("[recovery] the recovered capture could not be processed", e);
    }
  }
  const alive = new Set(await deps.existingTokens(staged.map((p) => p.token)));
  return { ...draft, staged: staged.filter((p) => alive.has(p.token)) };
}
