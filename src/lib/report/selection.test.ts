import { test } from "node:test";
import assert from "node:assert/strict";
import { allCodes, canGenerate, hasChoice, selectedCount, selectionArg, sync, toggle } from "./selection.ts";

const summary = [
  { code: "", count: 2 },
  { code: "2E", count: 0 },
  { code: "10A", count: 3 },
];

test("a choice exists only when there is a fraction code; a lone blank row is none", () => {
  assert.equal(hasChoice(summary), true);
  assert.equal(hasChoice([{ code: "", count: 4 }]), false);
  assert.equal(hasChoice([]), false);
  assert.equal(hasChoice([{ code: "A", count: 0 }]), true);
});

test("everything selected is sent as null, so fractions added later are in the report too", () => {
  assert.equal(selectionArg(summary, allCodes(summary)), null);
  assert.deepEqual(selectionArg(summary, new Set(["", "2E"])), ["", "2E"], "a subset is the list");
  assert.deepEqual(selectionArg(summary, new Set(["10A", ""])), ["", "10A"]);
  assert.equal(selectionArg([{ code: "", count: 3 }], new Set()), null, "no choice: all, whatever the set holds");
  assert.equal(selectionArg([], new Set()), null);
});

test("Generate needs a fraction when there is a choice, and never otherwise", () => {
  assert.equal(canGenerate(summary, new Set()), false);
  assert.equal(canGenerate(summary, new Set(["2E"])), true);
  assert.equal(canGenerate([], new Set()), true);
  assert.equal(canGenerate([{ code: "", count: 1 }], new Set()), true);
});

test("a tap with everything selected picks that fraction; later taps add and remove", () => {
  let sel = allCodes(summary);
  sel = toggle(summary, sel, "10A");
  assert.deepEqual([...sel], ["10A"], "narrowed to one apartment");
  sel = toggle(summary, sel, "2E");
  assert.deepEqual([...sel].sort(), ["10A", "2E"], "added");
  sel = toggle(summary, sel, "10A");
  assert.deepEqual([...sel], ["2E"], "removed");
  sel = toggle(summary, sel, "2E");
  assert.equal(sel.size, 0, "the last one can go: Generate is then disabled");
  assert.equal(canGenerate(summary, sel), false);
  sel = toggle(summary, new Set(["", "10A"]), "2E");
  assert.deepEqual(selectionArg(summary, sel), null, "adding the last missing one makes it 'all' again");
  // A single chip toggles instead of narrowing to itself.
  assert.equal(toggle([{ code: "A", count: 1 }], new Set(["A"]), "A").size, 0);
});

test("the input is never changed", () => {
  const sel = new Set(["10A"]);
  toggle(summary, sel, "2E");
  assert.deepEqual([...sel], ["10A"]);
});

test("the count adds up the open observations of the selected fractions", () => {
  assert.equal(selectedCount(summary, allCodes(summary)), 5);
  assert.equal(selectedCount(summary, new Set(["10A"])), 3);
  assert.equal(selectedCount(summary, new Set(["2E"])), 0);
  assert.equal(selectedCount(summary, new Set()), 0);
});

test("a re-read summary keeps the choice, drops what is gone and selects what is new", () => {
  const before = ["", "2E", "10A"];
  const after = [...summary, { code: "PC", count: 1 }];
  assert.deepEqual([...sync(after, new Set(["10A"]), before)].sort(), ["10A", "PC"], "PC is new: part of the default");
  assert.deepEqual([...sync(summary.slice(1), new Set(["", "10A"]), before)], ["10A"], "the blank row is gone");
  assert.deepEqual([...sync(summary, new Set(), null)].sort(), ["", "10A", "2E"], "first read: everything");
  assert.deepEqual([...sync(summary, new Set(), before)], [], "an empty choice stays empty");
});
