import { test } from "node:test";
import assert from "node:assert/strict";
import { preparePlans, type PrepareProgress } from "./prepare.ts";

function run(plans: string[], o: { done?: string[]; fails?: string[]; stopAfter?: string } = {}) {
  const prepared: string[] = [];
  const progress: PrepareProgress[] = [];
  let stopped = false;
  const result = preparePlans(plans, {
    complete: async (p) => (o.done ?? []).includes(p),
    prepare: async (p, on) => {
      prepared.push(p);
      on(50);
      if (o.stopAfter === p) stopped = true;
      if ((o.fails ?? []).includes(p)) throw new Error("pdf");
    },
    onProgress: (p) => progress.push(p),
    cancelled: () => stopped,
  });
  return result.then((failed) => ({ failed, prepared, progress }));
}

test("only the incomplete plans are prepared, in order, and counted", async () => {
  const r = await run(["a", "b", "c"], { done: ["b"] });
  assert.deepEqual(r.prepared, ["a", "c"]);
  assert.deepEqual(r.failed, []);
  assert.deepEqual(r.progress.at(-1), { index: 2, total: 2, percent: 50 });
});

test("nothing to do: no progress is shown", async () => {
  const r = await run(["a"], { done: ["a"] });
  assert.deepEqual([r.prepared, r.progress], [[], []]);
});

test("a plan that fails is reported and the next one is still prepared", async () => {
  const r = await run(["a", "b"], { fails: ["a"] });
  assert.deepEqual([r.prepared, r.failed], [["a", "b"], ["a"]]);
});

test("leaving the screen stops it, and what it interrupts is not a failure", async () => {
  const r = await run(["a", "b"], { stopAfter: "a", fails: ["a"] });
  assert.deepEqual([r.prepared, r.failed], [["a"], []]);
});
