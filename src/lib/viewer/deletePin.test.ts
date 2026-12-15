import test from "node:test";
import assert from "node:assert/strict";
import { deletePinThenRefresh } from "./deletePin.ts";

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
