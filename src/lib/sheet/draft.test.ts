import test, { mock } from "node:test";
import assert from "node:assert/strict";
import { createDraftSaver, MAX_AGE_MS, parseDraft, recoverDraft, reopenSheet, restoreTarget, serializeDraft, sheetSeed, type Reopen, type RecoveryDeps, type SheetDraft } from "./draft.ts";
import type { Annotation } from "../annotate/model.ts";

const NOW = 1_800_000_000_000;
const photo = (t: string, annotation: Annotation | null = null) => ({ token: t, path: `/data/tmp/${t}.jpg`, takenAt: "2026-10-08T09:00:00.000Z", annotation });
const ellipse: Annotation = { v: 1, shapes: [{ t: "ellipse", cx: 0.5, cy: 0.5, rx: 0.2, ry: 0.1 }] };
const draft = (over: Partial<SheetDraft> = {}): SheetDraft => ({
  v: 1, mode: "create", projectId: "p", planId: "pl", observationId: null, x: 0.25, y: 0.75,
  fraction: "A", description: "crack", staged: [photo("t1")], removed: [], annotations: {}, savedAt: NOW - 1000, ...over,
});

test("a draft round-trips", () => {
  const d = draft({ staged: [photo("t1"), photo("t2")], description: "Ático · área\nline 2" });
  assert.deepEqual(parseDraft(serializeDraft(d), NOW), d);
});

test("annotations round-trip; a draft from before them parses with none; a bad one drops the shapes, not the draft", () => {
  const d = draft({ mode: "edit", observationId: "o1", staged: [photo("t1", ellipse)], annotations: { ph1: ellipse, ph2: null } });
  assert.deepEqual(parseDraft(serializeDraft(d), NOW), d);
  const { annotations: _a, ...older } = draft();
  const old = JSON.stringify({ ...older, staged: [{ token: "t1", path: "/data/tmp/t1.jpg", takenAt: "2026-10-08T09:00:00.000Z" }] });
  assert.deepEqual(parseDraft(old, NOW), draft());
  const bad = JSON.stringify(draft({ staged: [photo("t1", { v: 1, shapes: [{ t: "ellipse", cx: 2, cy: 0, rx: 0.1, ry: 0.1 }] })], annotations: { ph1: { v: 9 } as never } }));
  assert.deepEqual(parseDraft(bad, NOW), draft({ annotations: {} }), "a staged photo loses the shapes; the stored photo's key is gone, so Save leaves it as stored");
  assert.equal(parseDraft(JSON.stringify({ ...draft(), annotations: [] }), NOW), null, "the wrong shape of field is no draft");
});

test("a stored photo's explicit clear survives the draft; an unparseable edit does not become one", () => {
  const raw = (annotations: Record<string, unknown>) => JSON.stringify({ ...draft({ mode: "edit", observationId: "o1", staged: [] }), annotations });
  const parsed = parseDraft(raw({ cleared: null, kept: ellipse, garbage: { v: 1, shapes: [{ t: "square" }] }, wrongType: 5, wrongVersion: { v: 2, shapes: ellipse.shapes }, empty: { v: 1, shapes: [] } }), NOW);
  assert.deepEqual(parsed?.annotations, { cleared: null, kept: ellipse }, "only the explicit clear and the valid edit remain");
  assert.ok(parsed && !("garbage" in parsed.annotations) && !("wrongType" in parsed.annotations));
});

test("nothing, garbage, wrong shape, too old or from the future is no draft", () => {
  for (const raw of [null, undefined, "", "{", "[]", "null", "{}", JSON.stringify({ ...draft(), v: 2 })]) {
    assert.equal(parseDraft(raw as string, NOW), null, String(raw));
  }
  assert.equal(parseDraft(serializeDraft(draft({ savedAt: NOW - MAX_AGE_MS - 1 })), NOW), null, "expired");
  assert.equal(parseDraft(serializeDraft(draft({ savedAt: NOW + 3_600_000 })), NOW), null, "future");
  assert.equal(parseDraft(serializeDraft(draft({ x: 1.5 })), NOW), null, "pin outside the plan");
  assert.equal(parseDraft(serializeDraft(draft({ mode: "edit", observationId: null })), NOW), null, "edit needs its observation");
  assert.equal(parseDraft(JSON.stringify({ ...draft(), staged: [{ token: 1 }] }), NOW), null, "bad photo");
});

test("saver: rapid changes write once, the last one", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const puts: string[] = [];
    const s = createDraftSaver(async (r) => void puts.push(r), 400);
    s.schedule(draft({ description: "a" }));
    mock.timers.tick(200);
    s.schedule(draft({ description: "ab" }));
    mock.timers.tick(399);
    assert.equal(puts.length, 0);
    mock.timers.tick(1);
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(puts.map((r) => JSON.parse(r).description), ["ab"]);
  } finally {
    mock.timers.reset();
  }
});

test("saver: flush writes now; clear cancels a pending write and is not overtaken", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const puts: string[] = [];
    const s = createDraftSaver(async (r) => void puts.push(r), 400);
    await s.flush(draft({ description: "now" }));
    assert.deepEqual(puts.map((r) => JSON.parse(r).description), ["now"]);
    s.schedule(draft({ description: "pending" }));
    await s.clear();
    mock.timers.tick(1000);
    await Promise.resolve();
    assert.equal(puts.length, 2);
    assert.equal(puts[1], "", "the pending write never happens; the draft is cleared");
  } finally {
    mock.timers.reset();
  }
});

const deps = (over: Partial<RecoveryDeps> = {}): RecoveryDeps & { cleared: number; taken: number } => {
  const d = {
    cleared: 0,
    taken: 0,
    loadRaw: async () => serializeDraft(draft()),
    takeCapture: async () => { d.taken++; return null; },
    stage: async (p: string) => photo(`staged-${p}`),
    existingTokens: async (t: string[]) => t,
    targetExists: async () => true,
    clear: async () => { d.cleared++; },
    now: () => NOW,
    ...over,
  };
  return d as never;
};

test("recovery: no draft stored is nothing to do, but the plugin's capture is still drained", async () => {
  const d = deps({ loadRaw: async () => null });
  assert.equal(await recoverDraft(d), null);
  assert.equal(d.taken, 1);
  assert.equal(d.cleared, 0);
});

test("recovery: an unusable stored draft is cleared; so is one whose plan is gone", async () => {
  const bad = deps({ loadRaw: async () => "{broken" });
  assert.equal(await recoverDraft(bad), null);
  assert.equal(bad.cleared, 1);
  const gone = deps({ targetExists: async () => false });
  assert.equal(await recoverDraft(gone), null);
  assert.equal(gone.cleared, 1);
});

test("recovery: the photo taken behind the camera is added to the restored sheet", async () => {
  const d = deps({ takeCapture: async () => "/cache/captures/IMG_1.jpg" });
  const r = await recoverDraft(d);
  assert.deepEqual(r?.staged.map((p) => p.token), ["t1", "staged-/cache/captures/IMG_1.jpg"]);
  assert.equal(r?.description, "crack");
  assert.equal(r?.fraction, "A");
  assert.equal(d.cleared, 0, "the draft stays stored until the sheet closes");
});

test("recovery: staged photos whose file is gone are dropped; an unreadable capture is skipped", async () => {
  const d = deps({
    loadRaw: async () => serializeDraft(draft({ staged: [photo("t1"), photo("t2")] })),
    existingTokens: async (t) => t.filter((x) => x !== "t1"),
    takeCapture: async () => "/cache/captures/bad.jpg",
    stage: async () => { throw { code: "unreadable_image" }; },
  });
  const r = await recoverDraft(d);
  assert.deepEqual(r?.staged.map((p) => p.token), ["t2"]);
});

test("recovery: a failing plugin (desktop) does not block restoring the draft", async () => {
  const r = await recoverDraft(deps({ takeCapture: async () => { throw new Error("unsupported"); } }));
  assert.equal(r?.description, "crack");
});

test("recovery: an edit draft keeps its observation and removed photos", async () => {
  const e = draft({ mode: "edit", observationId: "o1", removed: ["ph1"], staged: [] });
  const r = await recoverDraft(deps({ loadRaw: async () => serializeDraft(e) }));
  assert.equal(r?.observationId, "o1");
  assert.deepEqual(r?.removed, ["ph1"]);
});

test("saver: a failing write is reported, and later writes still go out", async () => {
  const errors: unknown[] = [];
  const puts: string[] = [];
  let fail = true;
  const s = createDraftSaver(async (r) => { if (fail) throw new Error("db locked"); puts.push(r); }, 400, (e) => errors.push(e));
  await s.flush(draft({ description: "a" }));
  assert.equal(errors.length, 1, "the failure is not swallowed");
  assert.equal((errors[0] as Error).message, "db locked");
  fail = false;
  await s.flush(draft({ description: "b" }));
  assert.deepEqual(puts.map((r) => JSON.parse(r).description), ["b"], "the chain survived the failure");
  assert.equal(errors.length, 1);
});

test("restore: a create draft reopens the create sheet; an edit draft only if its pin still exists", () => {
  assert.deepEqual(restoreTarget(draft(), []), { sheet: "create", selectedId: null });
  const edit = draft({ mode: "edit", observationId: "o1" });
  assert.deepEqual(restoreTarget(edit, ["o0", "o1"]), { sheet: "edit", selectedId: "o1" });
  assert.equal(restoreTarget(edit, ["o0"]), null, "the pin is gone: nothing to restore (the draft must be dropped, not kept for another sheet)");
});

/** The plan screen's part of a restore: what it holds to seed the next sheet (`restoredDraft`). */
function screen() {
  const held: { seed: SheetDraft | null; opened: Reopen[] } = { seed: null, opened: [] };
  const open = (r: Reopen) => {
    held.opened.push(r);
    held.seed = r.seed;
  };
  return { held, open };
}

test("restore: a cancelled visit question leaves nothing that could seed the next \"+\" (review of 0bea38c)", () => {
  const { held, open } = screen();
  let asked = 0;
  // The gate is asked and the user cancels: it never runs the action.
  const cancelled = () => { asked++; };
  assert.equal(reopenSheet(draft(), ["o0"], cancelled, open), "asked");
  assert.equal(asked, 1);
  assert.equal(held.opened.length, 0, "no sheet was reopened");
  assert.equal(held.seed, null, "the draft is not held while the question is open, nor after it was cancelled");
  // The next "+" opens a create sheet: it must start empty.
  assert.equal(sheetSeed(held.seed, "create"), null);
});

test("restore: while the visit question is open nothing is held; once the user continues, the draft seeds that sheet only", () => {
  const { held, open } = screen();
  let go: (() => void) | null = null;
  const gate = (action: () => void) => { go = action; };
  const d = draft({ x: 0.4, y: 0.6 });
  assert.equal(reopenSheet(d, [], gate, open), "asked");
  assert.equal(held.seed, null, "pending: nothing seeds a sheet yet");
  assert.equal(sheetSeed(held.seed, "create"), null);
  go!(); // "Continuar" / the visit was started
  assert.equal(held.opened.length, 1);
  assert.deepEqual(held.opened[0], { sheet: "create", selectedId: null, seed: d });
  assert.equal(sheetSeed(held.seed, "create"), d, "the reopened create sheet gets its input and photos");
  assert.equal(sheetSeed(held.seed, "edit"), null, "an edit sheet is never seeded by a create draft");
});

test("restore: an edit draft reopens at once, without the visit question; a pin that is gone drops the draft", () => {
  const edit = draft({ mode: "edit", observationId: "o1" });
  let asked = 0;
  const gate = () => { asked++; };
  const a = screen();
  assert.equal(reopenSheet(edit, ["o1"], gate, a.open), "opened");
  assert.equal(asked, 0, "an edit saves into no visit: no question");
  assert.deepEqual(a.held.opened[0], { sheet: "edit", selectedId: "o1", seed: edit });
  assert.equal(sheetSeed(a.held.seed, "edit"), edit);
  assert.equal(sheetSeed(a.held.seed, "create"), null);
  const b = screen();
  assert.equal(reopenSheet(edit, ["o0"], gate, b.open), "dropped");
  assert.equal(asked, 0);
  assert.equal(b.held.opened.length, 0);
  assert.equal(b.held.seed, null);
});

test("recovery: a plugin that never answers cannot block startup; recovery is skipped, the draft stays stored", async () => {
  const warnings: string[] = [];
  const d = deps({ takeCapture: () => new Promise<string | null>(() => {}), takeCaptureTimeoutMs: 20, warn: (m) => warnings.push(m) });
  const started = Date.now();
  const r = await recoverDraft(d);
  assert.equal(r, null, "no restore: the app starts normally");
  assert.ok(Date.now() - started < 1000, "and it did not wait for the plugin");
  assert.equal(warnings.length, 1, "the skip is logged");
  assert.match(warnings[0], /recovery skipped/);
  assert.equal(d.cleared, 0, "the stored draft is kept for a later start");
});

test("recovery: a plugin that answers within the timeout is used as before", async () => {
  const slow = deps({
    takeCapture: () => new Promise((r) => setTimeout(() => r("/cache/captures/IMG_2.jpg"), 5)),
    takeCaptureTimeoutMs: 500,
  });
  const r = await recoverDraft(slow);
  assert.deepEqual(r?.staged.map((p) => p.token), ["t1", "staged-/cache/captures/IMG_2.jpg"]);
});
