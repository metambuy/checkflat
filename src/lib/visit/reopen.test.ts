import { test } from "node:test";
import assert from "node:assert/strict";
import { reopenFlow, type ReopenSteps } from "./reopen.ts";

/** Fake steps that record what happened; `asks` is the user's answer, `gateOpens` whether the gate lets the action run. */
function steps(asks: boolean, gateOpens: boolean) {
  const log: string[] = [];
  const s: ReopenSteps = {
    confirm: async () => (log.push("ask"), asks),
    gate: async (go) => {
      log.push("gate");
      if (gateOpens) await go();
    },
    reopen: async () => void log.push("reopen"),
  };
  return { s, log };
}

test("reopen in the visit that resolved it is an undo: no question, no gate", async () => {
  const { s, log } = steps(true, true);
  assert.equal(await reopenFlow("reopen", s), "reopened");
  assert.deepEqual(log, ["reopen"]);
});

test("from an earlier visit: the question, then the gate, then the reopening, in that order", async () => {
  const { s, log } = steps(true, true);
  assert.equal(await reopenFlow("reopen_earlier", s), "reopened");
  assert.deepEqual(log, ["ask", "gate", "reopen"]);
});

test("cancelling the question changes nothing: no gate, no reopening", async () => {
  const { s, log } = steps(false, true);
  assert.equal(await reopenFlow("reopen_earlier", s), "cancelled");
  assert.deepEqual(log, ["ask"]);
});

test("cancelling the gate (the start dialog or the visit question) changes nothing: no reopening", async () => {
  const { s, log } = steps(true, false);
  assert.equal(await reopenFlow("reopen_earlier", s), "cancelled");
  assert.deepEqual(log, ["ask", "gate"]);
});

test("a failing reopening is the caller's to show: the flow does not swallow it", async () => {
  const { s } = steps(true, true);
  s.reopen = async () => {
    throw new Error("no_open_visit");
  };
  await assert.rejects(() => reopenFlow("reopen_earlier", s), /no_open_visit/);
});
