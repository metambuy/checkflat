import { test } from "node:test";
import assert from "node:assert/strict";
import { continuedVisits, gate, localToday, longDate, shortDate } from "./gate.ts";

const today = "2026-12-16";
const visit = (id: string, date: string) => ({ id, date });

test("no open visit: the start dialog comes first", () => {
  assert.equal(gate(null, today, new Set()), "start");
  assert.equal(gate(null, today, new Set(["v1"])), "start", "continuing a visit says nothing when none is open");
});

test("an open visit dated today: no question", () => {
  assert.equal(gate(visit("v1", today), today, new Set()), "ok");
});

test("an open visit dated another day: ask — Continue or end it and start a new one", () => {
  assert.equal(gate(visit("v1", "2026-12-15"), today, new Set()), "ask", "yesterday's");
  assert.equal(gate(visit("v1", "2026-12-17"), today, new Set()), "ask", "a date ahead (a typo) is not today's either");
  assert.equal(gate(visit("v1", "2025-12-16"), today, new Set()), "ask", "same day and month, another year");
});

test("after Continue the same visit is not asked about again; another visit is", () => {
  const continued = new Set<string>();
  const open = visit("v1", "2026-12-15");
  assert.equal(gate(open, today, continued), "ask");
  continued.add(open.id);
  assert.equal(gate(open, today, continued), "ok", "not at every pin of a long visit");
  assert.equal(gate(visit("v2", "2026-12-14"), today, continued), "ask", "a different visit is asked about on its own");
});

test("the remembered choice is shared by every screen (one set, forgotten at restart)", () => {
  assert.equal(continuedVisits.size, 0);
  continuedVisits.add("v9");
  assert.equal(gate(visit("v9", "2026-01-01"), today, continuedVisits), "ok");
  continuedVisits.clear();
});

test("the device's local day, dd.mm for the question and dd.mm.yyyy for the card", () => {
  assert.equal(localToday(new Date(2026, 11, 6, 23, 59)), "2026-12-06", "local time, zero-padded: not the UTC day");
  assert.equal(localToday(new Date(2026, 0, 1, 0, 0)), "2026-01-01");
  assert.equal(shortDate("2026-12-15"), "15.12");
  assert.equal(longDate("2026-12-15"), "15.12.2026");
  assert.equal(shortDate("soon"), "soon");
  assert.equal(longDate("soon"), "soon");
});
