import { test } from "node:test";
import assert from "node:assert/strict";
import { pickArchive } from "./pick.ts";

function run(picked: { token: string } | null, closed: boolean, fails = false) {
  const discarded: string[] = [];
  const result = pickArchive({
    pick: async () => picked,
    closed: () => closed,
    discard: async (token) => {
      discarded.push(token);
      if (fails) throw new Error("held");
    },
  });
  return result.then((r) => ({ r, discarded }));
}

test("an open dialog gets the file, or null when the picker was cancelled", async () => {
  assert.deepEqual(await run({ token: "t" }, false), { r: { token: "t" }, discarded: [] });
  assert.deepEqual(await run(null, false), { r: null, discarded: [] });
});

test("a dialog closed during the check: the staged copy is discarded", async () => {
  assert.deepEqual(await run({ token: "t" }, true), { r: "closed", discarded: ["t"] });
  assert.deepEqual(await run({ token: "t" }, true, true), { r: "closed", discarded: ["t"] });
  assert.deepEqual(await run(null, true), { r: "closed", discarded: [] });
});
