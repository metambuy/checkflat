import { test } from "node:test";
import assert from "node:assert/strict";
import { descriptionStart, filterRows, fractionChips, listRoute, planFromList, reopenedFrom, rowAction, statusCounts, statusRows, thumbBatches, withThumbs } from "./rows.ts";

const rows = [
  { id: "1", fraction: "A" },
  { id: "2", fraction: "B" },
  { id: "3", fraction: "" },
  { id: "4", fraction: "A" },
];

test("the filter keeps the rows of one fraction in their order; null keeps all", () => {
  assert.deepEqual(filterRows(rows, null).map((r) => r.id), ["1", "2", "3", "4"]);
  assert.deepEqual(filterRows(rows, "A").map((r) => r.id), ["1", "4"]);
  assert.deepEqual(filterRows(rows, "Z"), []);
  assert.deepEqual(filterRows(rows, ""), [rows[2]], "an empty code selects the rows without a fraction");
});

test("chips: 'no fraction' first only when rows without one exist, then the project's fractions, then codes only the rows carry; no duplicates", () => {
  assert.deepEqual(fractionChips(["A", "B"], rows), ["", "A", "B"]);
  assert.deepEqual(fractionChips(["B"], rows), ["", "B", "A"], "A was deleted from the list but still has observations");
  assert.deepEqual(fractionChips(["A", "B"], rows.filter((r) => r.fraction !== "")), ["A", "B"], "no blank rows, no blank chip");
  assert.deepEqual(fractionChips([], []), []);
  assert.deepEqual(fractionChips(["PC"], [{ fraction: "X" }, { fraction: "X" }]), ["PC", "X"]);
  assert.deepEqual(fractionChips([], [{ fraction: "" }, { fraction: "" }]), [""]);
});

test("the blank chip filters to the rows without a fraction", () => {
  assert.deepEqual(filterRows(rows, "").map((r) => r.id), ["3"]);
});

test("description start: one line, whitespace collapsed, cut with an ellipsis", () => {
  assert.equal(descriptionStart("  Fissura\n\nna   parede \t da sala "), "Fissura na parede da sala");
  assert.equal(descriptionStart(""), "");
  const long = "x".repeat(200);
  const cut = descriptionStart(long, 80);
  assert.equal(Array.from(cut).length, 80);
  assert.ok(cut.endsWith("…"));
  assert.equal(descriptionStart("a".repeat(80), 80), "a".repeat(80), "exactly the limit stays whole");
  assert.equal(descriptionStart("ação ".repeat(30), 10), "ação ação…", "never cuts inside a character; trailing space dropped");
});

test("the routes in and out of the list", () => {
  assert.deepEqual(listRoute("p"), { name: "observations", projectId: "p", from: null, filter: null, scrollTop: 0, status: "open" });
  assert.deepEqual(listRoute("p", "pl", "A", 12), { name: "observations", projectId: "p", from: { planId: "pl" }, filter: "A", scrollTop: 12, status: "open" });
  const plan = planFromList(listRoute("p"), { id: "o", planId: "pl" }, "A", 5);
  assert.equal(plan.name, "plan");
  if (plan.name === "plan") {
    assert.equal(plan.focusId, "o");
    assert.equal(plan.from?.filter, "A");
    assert.equal(plan.from?.scrollTop, 5);
  }
});

const thumbRow = (id: string, photoId: string | null, thumbPath: string | null) => ({ id, photoId, thumbPath });

test("thumbnails are asked for in list order, in batches, only for rows that have a photo and no thumbnail yet", () => {
  const rows = [
    thumbRow("1", "p1", null),
    thumbRow("2", null, null), // no photo: nothing to make
    thumbRow("3", "p3", "/t/p3.thumb.jpg"), // already made
    thumbRow("4", "p4", null),
    thumbRow("5", "p5", null),
    thumbRow("6", "p6", null),
  ];
  assert.deepEqual(thumbBatches(rows, 2), [["p1", "p4"], ["p5", "p6"]]);
  assert.deepEqual(thumbBatches(rows, 4), [["p1", "p4", "p5", "p6"]]);
  assert.deepEqual(thumbBatches(rows.slice(2, 3)), [], "nothing to make: no call at all");
  assert.deepEqual(thumbBatches([]), []);
  assert.equal(thumbBatches(Array.from({ length: 9 }, (_, i) => thumbRow(String(i), `p${i}`, null))).length, 3, "default batch of 4");
});

test("arrived thumbnails go to their rows; the others, and rows without a photo, are untouched", () => {
  const rows = [thumbRow("1", "p1", null), thumbRow("2", null, null), thumbRow("3", "p3", null)];
  const next = withThumbs(rows, [{ photoId: "p3", path: "/t/p3.thumb.jpg" }, { photoId: "ghost", path: "/t/x" }]);
  assert.deepEqual(next, [thumbRow("1", "p1", null), thumbRow("2", null, null), thumbRow("3", "p3", "/t/p3.thumb.jpg")]);
  assert.equal(next[0], rows[0], "an untouched row is the same object");
  assert.equal(withThumbs(rows, []), rows, "nothing arrived: the same array, no re-render");
  assert.deepEqual(rows[2], thumbRow("3", "p3", null), "the input is not modified");
});

// ---- Sprint 7c (D-032): status filters, the row's action ----

const obs = (id: string, created: string | null, resolvedAt: string | null, resolvedVisit: string | null = null) => ({ id, createdVisitId: created, resolvedAt, resolvedVisitId: resolvedVisit });
const all = [
  obs("a", "v1", null), // open since visit 1
  obs("b", "v1", "2026-12-10T10:00:00.000Z", "v2"), // resolved in visit 2
  obs("c", "v2", null), // new in visit 2
  obs("d", "v2", "2026-12-10T11:00:00.000Z", "v2"), // new and resolved in visit 2
  obs("e", null, null), // no visit recorded
];

test("the status chips: open, resolved, and new in this visit (whether still open or resolved there)", () => {
  assert.deepEqual(statusRows(all, "open", "v2").map((r) => r.id), ["a", "c", "e"]);
  assert.deepEqual(statusRows(all, "resolved", "v2").map((r) => r.id), ["b", "d"]);
  assert.deepEqual(statusRows(all, "new", "v2").map((r) => r.id), ["c", "d"]);
  assert.deepEqual(statusRows(all, "new", "v1").map((r) => r.id), ["a", "b"], "another visit's news");
  assert.deepEqual(statusRows(all, "new", null), [], "without a visit nothing is new");
  assert.deepEqual(statusRows([], "open", "v2"), []);
});

test("the counts on the chips follow the same rules", () => {
  assert.deepEqual(statusCounts(all, "v2"), { open: 3, resolved: 2, new: 2 });
  assert.deepEqual(statusCounts(all, null), { open: 3, resolved: 2, new: 0 });
});

test("the status and the fraction filters combine", () => {
  const rows = [
    { ...obs("1", "v2", null), fraction: "A" },
    { ...obs("2", "v2", "2026-12-10T10:00:00.000Z", "v2"), fraction: "A" },
    { ...obs("3", "v2", null), fraction: "B" },
  ];
  assert.deepEqual(filterRows(statusRows(rows, "open", "v2"), "A").map((r) => r.id), ["1"]);
  assert.deepEqual(filterRows(statusRows(rows, "resolved", "v2"), "A").map((r) => r.id), ["2"]);
  assert.deepEqual(filterRows(statusRows(rows, "resolved", "v2"), "B"), []);
});

test("Resolve while open; Reopen at once for what the open visit resolved; with a question for an earlier visit's", () => {
  assert.equal(rowAction(obs("a", "v1", null), "v2"), "resolve");
  assert.equal(rowAction(obs("a", "v1", null), null), "resolve", "the gate then starts a visit");
  assert.equal(rowAction(obs("b", "v1", "2026-12-10T10:00:00.000Z", "v2"), "v2"), "reopen");
  assert.equal(rowAction(obs("b", "v1", "2026-12-10T10:00:00.000Z", "v2"), "v3"), "reopen_earlier", "resolved in an earlier visit: the same number comes back, after a question (D-033)");
  assert.equal(rowAction(obs("b", "v1", "2026-12-10T10:00:00.000Z", "v2"), null), "reopen_earlier", "no open visit: the gate starts one");
});

test("an observation a later visit reopened keeps the closing visit and is open everywhere", () => {
  // Closed in v2, reopened in v3: no resolvedAt, resolvedVisitId still v2.
  const reopened = { ...obs("r", "v1", null, "v2"), resolvedVisitNumber: 2, fraction: "A" };
  const rows = [reopened, obs("a", "v1", null), obs("c", "v1", "2026-12-10T10:00:00.000Z", "v2")];
  assert.deepEqual(statusRows(rows, "open", "v3").map((r) => r.id), ["r", "a"], "Em aberto");
  assert.deepEqual(statusRows(rows, "resolved", "v3").map((r) => r.id), ["c"], "not under Resolvidas");
  assert.deepEqual(statusCounts(rows, "v3"), { open: 2, resolved: 1, new: 0 });
  assert.equal(rowAction(reopened, "v3"), "resolve", "it is open: Resolver, not Reabrir");
  assert.equal(rowAction(reopened, "v2"), "resolve", "even while the visit that had closed it is the open one");
  assert.equal(reopenedFrom(reopened), 2, "the row says where it had been closed");
  assert.equal(reopenedFrom({ resolvedAt: "2026-12-10T10:00:00.000Z", resolvedVisitNumber: 2 }), null, "a closed one is not 'reopened'");
  assert.equal(reopenedFrom({ resolvedAt: null, resolvedVisitNumber: null }), null);
});

test("the list route remembers the status through a plan and back", () => {
  const list = listRoute("p", null, "A", 0, "resolved");
  assert.equal(list.status, "resolved");
  const plan = planFromList(list, { id: "o", planId: "pl" }, "A", 90, "resolved");
  assert.equal(plan.name === "plan" && plan.from?.status, "resolved");
  assert.equal(listRoute("p").status, "open", "open is the default");
  const kept = planFromList(list, { id: "o", planId: "pl" }, null, 0);
  assert.equal(kept.name === "plan" && kept.from?.status, "resolved", "the status the list was opened with stays when none is given");
});
