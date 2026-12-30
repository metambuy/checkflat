// The observation sheet's unsaved input, kept in the `setting` table (SQLite: durable and
// synchronous, unlike WebView storage that may not be flushed when Android kills the app) while
// the sheet is open, so a photo taken while the app was killed behind the camera lands in the
// sheet it was meant for. Written on every change (debounced) and immediately before the camera or
// picker opens; cleared whenever the sheet closes (save, cancel, Back, leaving the screen).
import { parseAnnotation, type Annotation } from "../annotate/model.ts";
import type { StagedPhoto } from "../api";

/** The core deletes this setting in the transaction that saves the sheet (`settings::SHEET_DRAFT`). */
export const DRAFT_KEY = "sheet_draft";
/** Same as the `tmp/` rule for staged files: an older draft has nothing left to recover. */
export const MAX_AGE_MS = 24 * 3600 * 1000;

/** A camera photo in a sheet: its original, and the staged copy made from it. */
export interface SheetCapture {
  path: string;
  token: string;
}

export interface SheetState {
  /** This opening of the sheet, kept through a restore: a photo goes back only to the form it was taken for (D-036). "" in a draft from before it. */
  formId: string;
  /** Camera photos already among the photos, by the path of their original, so a kill cannot add one twice. */
  captures: SheetCapture[];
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
  if (d.captures !== undefined && !Array.isArray(d.captures)) return null;
  const captures: SheetCapture[] = [];
  for (const c of (d.captures as unknown[] | undefined) ?? []) {
    if (isStr(c)) captures.push({ path: c, token: "" }); // test builds of Sprint 8c up to 136
    else if (typeof c === "object" && c !== null && isStr((c as SheetCapture).path) && isStr((c as SheetCapture).token)) captures.push({ path: (c as SheetCapture).path, token: (c as SheetCapture).token });
    else return null;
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
    formId: isStr(d.formId) ? d.formId : "",
    captures,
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
  /** Write now; resolves when that is over: true if it is stored. */
  flush(d: SheetDraft): Promise<boolean>;
  /** Before the sheet is saved: what is pending is written, and nothing is on its way that could store the draft again after the save has deleted it (D-036). */
  drain(): Promise<unknown>;
  /** Forget the draft: cancels a pending write, then stores "". */
  clear(): Promise<unknown>;
}

/** Debounced, ordered writes: a clear can never be overtaken by an earlier write. */
export function createDraftSaver(put: (raw: string) => Promise<void>, delayMs = 400, onError?: (e: unknown) => void): DraftSaver {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let latest: SheetDraft | null = null;
  let chain: Promise<boolean> = Promise.resolve(true);
  // A failed write must not break the chain (later writes still go out), but it must be heard:
  // a draft that is never stored means recovery silently does not work.
  const enqueue = (raw: string) =>
    (chain = chain
      .then(() => put(raw))
      .then(
        () => true,
        (e) => {
          onError?.(e);
          return false;
        },
      ));
  const cancelTimer = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const write = (): Promise<boolean> => {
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
    drain: write,
    clear() {
      cancelTimer();
      latest = null;
      return enqueue("");
    },
  };
}

/**
 * Forgets the originals of the camera photos in `paths`, which are among the sheet's photos, once the
 * sheet's draft that lists them is stored. If it could not be stored (a full disk) they stay: a photo
 * whose only trace is the open page would be lost if the app were closed (D-036). Returns the paths
 * still not forgotten.
 */
export async function settleCaptures(paths: string[], store: () => Promise<boolean>, forget: (path: string) => Promise<void>): Promise<string[]> {
  if (paths.length === 0 || !(await store().catch(() => false))) return paths;
  const left: string[] = [];
  for (const p of paths) await forget(p).catch(() => left.push(p));
  return left;
}

// --- Startup recovery --------------------------------------------------------------------------
// At startup: if the sheet was open when the app died, bring back its input, plus the photo that
// was being taken (a capture that finished while the app was not running). A photo taken for any
// other form is never added by itself: it is handed back as `waiting`, and the user is asked
// (recovered.svelte.ts).

/** How long startup waits for the plugin's pending captures before it gives up and starts normally. */
export const RECOVERY_TIMEOUT_MS = 3000;

/** A photo taken while the app was not running: its original, and the form it was taken for. */
export interface PendingCapture {
  path: string;
  form: string;
}

/** After the camera ended without a photo for its form: the ones it left for the user to place (no form), except those already offered since the app started. */
export const toOffer = (pending: PendingCapture[], offered: ReadonlySet<string>): PendingCapture[] => pending.filter((c) => c.form === "" && !offered.has(c.path));

export interface Recovery {
  /** The draft to restore, with the captures of its own form added to its photos. */
  draft: SheetDraft | null;
  /** The captures that belong to no open form. */
  waiting: PendingCapture[];
}

export interface RecoveryDeps {
  loadRaw: () => Promise<string | null>;
  /** The plugin's pending captures. Reading takes nothing: each is offered at every start until it is forgotten. */
  captures: () => Promise<PendingCapture[]>;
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
  capturesTimeoutMs?: number;
}

/**
 * What to bring back. The captures added to the draft are listed in `draft.captures`; they stay
 * pending until the restored sheet has stored them (it then forgets them), so a kill, or a visit
 * question that is cancelled, never loses one.
 */
export async function recoverDraft(deps: RecoveryDeps): Promise<Recovery> {
  const raw = await deps.loadRaw();
  const draft = parseDraft(raw, deps.now());
  // The plugin call must never hold startup hostage (a hung plugin, a dead bridge): past the
  // timeout recovery is skipped and the app starts normally. The stored draft and the captures
  // stay, so a later start can still restore them.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const outcome = await Promise.race([
    Promise.resolve()
      .then(() => deps.captures())
      .catch((): PendingCapture[] => []), // no plugin or it failed: nothing recovered
    new Promise<"timeout">((resolve) => {
      timer = setTimeout(() => resolve("timeout"), deps.capturesTimeoutMs ?? RECOVERY_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
  if (outcome === "timeout") {
    (deps.warn ?? console.warn)(`[recovery] the plugin did not answer within ${deps.capturesTimeoutMs ?? RECOVERY_TIMEOUT_MS} ms; recovery skipped`);
    return { draft: null, waiting: [] };
  }
  if (!draft || !(await deps.targetExists(draft))) {
    if (raw) await deps.clear(); // malformed, expired, or its plan or pin is gone
    return { draft: null, waiting: outcome };
  }
  const alive = new Set(await deps.existingTokens(draft.staged.map((p) => p.token)));
  let staged = [...draft.staged];
  let captures = [...draft.captures];
  const waiting: PendingCapture[] = [];
  for (const c of outcome) {
    const known = captures.find((x) => x.path === c.path);
    if (known) {
      // Stored with the draft just before the app was closed. If its copy is gone since (the 24 h rule
      // of tmp/), it is made again from the original; until then the original must not be forgotten.
      const old = staged.find((p) => p.token === known.token);
      if (!old || alive.has(old.token)) continue; // removed by the user, or there
      try {
        const copy = { ...(await deps.stage(c.path)), annotation: old.annotation };
        alive.add(copy.token);
        staged = staged.map((p) => (p === old ? copy : p));
        captures = captures.map((x) => (x === known ? { path: c.path, token: copy.token } : x));
      } catch (e) {
        captures = captures.filter((x) => x !== known);
        console.warn("[recovery] the photo's copy is gone and could not be made again", e);
      }
      continue;
    }
    if (draft.formId === "" || c.form !== draft.formId) {
      waiting.push(c);
      continue;
    }
    try {
      const copy = await deps.stage(c.path);
      alive.add(copy.token);
      staged.push(copy);
      captures.push({ path: c.path, token: copy.token });
    } catch (e) {
      console.warn("[recovery] the recovered capture could not be processed", e);
    }
  }
  return { draft: { ...draft, staged: staged.filter((p) => alive.has(p.token)), captures }, waiting };
}
