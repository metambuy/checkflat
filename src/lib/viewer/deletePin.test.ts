import test from "node:test";
import assert from "node:assert/strict";
import { askDelete, deletePinThenRefresh, nothingStarted } from "./deletePin.ts";

type Pin = { id: string; ref: string };
const before: Pin[] = [{ id: "a", ref: "LAM-01" }, { id: "b", ref: "LAM-02" }, { id: "c", ref: "LAM-03" }];

const run = (over: { remove?: () => Promise<void>; reread?: () => Promise<Pin[]> }) => {
  let pins = before;
  const events: string[] = [];
  const done = deletePinThenRefresh<Pin>("b", {
    remove: async () => void events.push("remove"),
    reread: async () => [{ id: "a", ref: "LAM-01" }, { id: "c", ref: "LAM-02" }],
    ...over,
    setPins: (f) => void (pins = f(pins)),
    onDeleted: () => void events.push(`deleted:${pins.map((p) => p.id).join("")}`),
    onError: (e) => void events.push(`error:${(e as Error).message}`),
  });
  return { done, events, pins: () => pins };
};

test("a delete removes the pin locally, then the re-read brings the new labels", async () => {
  const r = run({});
  assert.equal(await r.done, true);
  assert.deepEqual(r.events, ["remove", "deleted:ac"], "the pin left the list before onDeleted");
  assert.deepEqual(r.pins(), [{ id: "a", ref: "LAM-01" }, { id: "c", ref: "LAM-02" }]);
});

// Review of PR 12, finding 3.
test("a failed re-read after a delete shows the error and never draws the deleted pin again", async () => {
  const r = run({ reread: async () => { throw new Error("ipc"); } });
  assert.equal(await r.done, true, "the delete did succeed");
  assert.deepEqual(r.events, ["remove", "deleted:ac", "error:ipc"]);
  assert.deepEqual(r.pins().map((p) => p.id), ["a", "c"]);
});

test("a failed delete changes nothing on screen", async () => {
  const r = run({ remove: async () => { throw new Error("db"); } });
  assert.equal(await r.done, false);
  assert.deepEqual(r.events, ["error:db"]);
  assert.equal(r.pins(), before);
});

// Review of PR 12, finding 5: the effect is read before the dialog opens; meanwhile the user may
// select another pin or close the selection.
const ask = async (selectedAfter: string | null, effect: () => Promise<string> = async () => "effect-of-x") => {
  let selected: string | null = "x";
  const opened: string[] = [];
  const errors: string[] = [];
  const done = askDelete("x", {
    effect: async () => {
      const e = await effect();
      selected = selectedAfter; // the user acted while the effect was on its way
      return e;
    },
    selectedId: () => selected,
    idle: () => true,
    open: (e) => void opened.push(e),
    onError: (e) => void errors.push((e as Error).message),
  });
  return { ok: await done, opened, errors };
};

test("the delete dialog opens when the same pin is still selected", async () => {
  assert.deepEqual(await ask("x"), { ok: true, opened: ["effect-of-x"], errors: [] });
});

test("the delete dialog stays closed when another pin, or none, was selected meanwhile", async () => {
  assert.deepEqual(await ask("y"), { ok: false, opened: [], errors: [] });
  assert.deepEqual(await ask(null), { ok: false, opened: [], errors: [] });
});

test("a failed effect read shows the error and opens nothing", async () => {
  assert.deepEqual(await ask("x", async () => { throw new Error("ipc"); }), { ok: false, opened: [], errors: ["ipc"] });
});

// Cloud review of PR 12: Edit and Move stay usable while the effect is read and keep the selection,
// so the dialog must not open over an edit sheet, a move or a running save of the same pin.
test("the delete dialog stays closed when a sheet, a move or a save started meanwhile", async () => {
  const idle = { sheetOpen: false, moving: null as string | null, saving: false };
  assert.equal(nothingStarted(idle), true);
  for (const started of [{ ...idle, sheetOpen: true }, { ...idle, moving: "x" }, { ...idle, saving: true }]) {
    let now = idle;
    const opened: string[] = [];
    const ok = await askDelete("x", {
      effect: async () => {
        now = started; // the user tapped Edit or Move while the effect was on its way
        return "effect-of-x";
      },
      selectedId: () => "x",
      idle: () => nothingStarted(now),
      open: (e) => void opened.push(e),
      onError: () => assert.fail("no error"),
    });
    assert.deepEqual({ ok, opened }, { ok: false, opened: [] }, JSON.stringify(started));
  }
});
