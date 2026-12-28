import { test } from "node:test";
import assert from "node:assert/strict";
import { largeReport, largeReportKey } from "./large.ts";

const estimate = (over: boolean) => ({ open: 56, photos: 168, closed: 95, mb: 660, over });

function run(o: { android?: boolean; over?: boolean; fails?: boolean }) {
  const warned: unknown[] = [];
  const result = largeReport({
    isAndroid: async () => o.android ?? true,
    estimate: async () => {
      if (o.fails) throw new Error("db");
      return estimate(o.over ?? true);
    },
    warn: (e) => void warned.push(e),
  });
  return result.then((r) => ({ r, warned }));
}

test("over the limit on Android: the question, with the counts", async () => {
  assert.deepEqual((await run({})).r, estimate(true));
});

test("under the limit, or on a desktop: no question", async () => {
  assert.equal((await run({ over: false })).r, null);
  assert.equal((await run({ android: false })).r, null);
});

test("a failed estimate is reported and does not stop the report", async () => {
  const { r, warned } = await run({ fails: true });
  assert.equal(r, null);
  assert.equal(warned.length, 1);
});

test("leaving fractions out is suggested only when more than one selected fraction has something to print", () => {
  const s = [
    { code: "", count: 3, closed: 0 },
    { code: "A", count: 0, closed: 95 },
    { code: "B", count: 0, closed: 0 },
  ];
  assert.equal(largeReportKey(s, new Set(["", "A", "B"])), "report.large_split");
  assert.equal(largeReportKey(s, new Set(["A", "B"])), "report.large", "B is empty: leaving it out saves nothing");
  assert.equal(largeReportKey([{ code: "", count: 200, closed: 0 }], new Set([""])), "report.large");
});
