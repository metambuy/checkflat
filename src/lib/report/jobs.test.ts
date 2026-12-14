import { test } from "node:test";
import assert from "node:assert/strict";
import { FOLLOW_INTERVAL_MS, adoptBackendRun, runningJob, startJob, watchRunning } from "./jobs.ts";

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

test("one job per project while it runs; a remounted screen gets the same job and its info", async () => {
  const d = deferred<string>();
  let runs = 0;
  const first = startJob("p", "en", () => (runs++, d.promise));
  const second = startJob("p", "pt", () => (runs++, Promise.resolve("other")));
  assert.equal(second, first);
  assert.deepEqual(runningJob("p"), { job: first, info: "en" }, "the first run's info, not the second call's");
  assert.equal(runs, 1);
  assert.equal(runningJob("q"), null, "other projects are independent");
  d.resolve("done");
  assert.equal(await first, "done");
  assert.equal(runningJob("p"), null, "settled jobs are forgotten");
  assert.equal(await startJob("p", "pt", () => (runs++, Promise.resolve("again"))), "again");
  assert.equal(runs, 2);
});

test("a failed job is forgotten too, and its error reaches whoever awaits it", async () => {
  const d = deferred<string>();
  const job = startJob("f", null, () => d.promise);
  d.reject(new Error("boom"));
  await assert.rejects(job, /boom/);
  assert.equal(runningJob("f"), null);
});

type Run = { projectId: string; lang: string } | null;
/** A backend that answers `answers` in turn (then no run) and records its pauses. */
function backend(answers: Run[], onSleep: () => void = () => {}) {
  const b = {
    looks: 0,
    sleeps: [] as number[],
    running: async () => answers[b.looks++] ?? null,
    sleep: async (ms: number) => {
      b.sleeps.push(ms);
      onSleep();
    },
  };
  return b;
}

test("a reloaded page adopts the backend's run as a job until it ends (D-030)", async () => {
  const seen: boolean[] = [];
  const stop = watchRunning((r) => seen.push(r));
  const b = backend([{ projectId: "ad1", lang: "pt" }, { projectId: "ad1", lang: "pt" }, { projectId: "ad1", lang: "pt" }, null]);
  const found = await adoptBackendRun(b);
  assert.deepEqual(found, { projectId: "ad1", lang: "pt" });
  const job = runningJob<null, string>("ad1");
  assert.ok(job, "registered like a job of this page");
  assert.equal(job.info, "pt", "the run's language");
  assert.deepEqual(seen, [false, true], "watchRunning counts it: Back at the root backgrounds the app");
  assert.equal(await job.job, null, "settles to null: its result is in the history");
  assert.equal(runningJob("ad1"), null, "forgotten once the backend is idle");
  assert.deepEqual(seen, [false, true, false]);
  assert.equal(b.looks, 4);
  assert.deepEqual(b.sleeps, [FOLLOW_INTERVAL_MS, FOLLOW_INTERVAL_MS, FOLLOW_INTERVAL_MS]);
  stop();
});

test("an idle backend adopts nothing and tells nobody", async () => {
  const seen: boolean[] = [];
  const stop = watchRunning((r) => seen.push(r));
  const b = backend([null]);
  assert.equal(await adoptBackendRun(b), null);
  assert.equal(b.looks, 1);
  assert.deepEqual(b.sleeps, []);
  assert.deepEqual(seen, [false], "only the initial call");
  stop();
});

test("the app root and the card can both adopt: one job, never a second poll", async () => {
  const b = backend([{ projectId: "ad2", lang: "en" }, { projectId: "ad2", lang: "en" }, { projectId: "ad2", lang: "en" }, null, null, null]);
  const [first, second] = await Promise.all([adoptBackendRun(b), adoptBackendRun(b)]);
  assert.deepEqual([first?.projectId, second?.projectId], ["ad2", "ad2"]);
  const job = runningJob<null, string>("ad2")!;
  await job.job;
  assert.equal(b.sleeps.length, 2, "one poll loop, not two");
});

test("a job this page started is never replaced by an adopted one", async () => {
  const d = deferred<string>();
  const local = startJob("ad3", "en", () => d.promise);
  const b = backend([{ projectId: "ad3", lang: "pt" }]);
  assert.deepEqual(await adoptBackendRun(b), { projectId: "ad3", lang: "pt" });
  assert.deepEqual(runningJob("ad3"), { job: local, info: "en" }, "the local job and its info stay");
  assert.deepEqual(b.sleeps, [], "no polling for it");
  d.resolve("done");
  await local;
});

test("an adopted run of another project is counted but not this project's", async () => {
  const b = backend([{ projectId: "ad4", lang: "en" }, null]);
  await adoptBackendRun(b);
  assert.equal(runningJob("ad5"), null);
  assert.ok(runningJob("ad4"));
  await runningJob<null, string>("ad4")!.job;
});

test("the adopted job ends when another project's run takes the slot", async () => {
  const b = backend([{ projectId: "ad6", lang: "en" }, { projectId: "ad7", lang: "pt" }]);
  await adoptBackendRun(b);
  assert.equal(await runningJob<null, string>("ad6")!.job, null);
  assert.equal(runningJob("ad6"), null);
});

test("a failing look rejects the adopted job and frees the project instead of showing 'Generating' for ever", async () => {
  const seen: boolean[] = [];
  const stop = watchRunning((r) => seen.push(r));
  let calls = 0;
  const b = {
    running: async () => {
      if (calls++ === 0) return { projectId: "ad8", lang: "en" };
      throw new Error("ipc down");
    },
    sleep: async () => {},
  };
  await adoptBackendRun(b);
  await assert.rejects(runningJob("ad8")!.job, /ipc down/);
  assert.equal(runningJob("ad8"), null);
  assert.deepEqual(seen, [false, true, false]);
  stop();
});

test("watchRunning reports whether any job runs, now and on every change (D-029)", async () => {
  const seen: boolean[] = [];
  const stop = watchRunning((r) => seen.push(r));
  assert.deepEqual(seen, [false], "told at once");
  const d = deferred<string>();
  const job = startJob("w", null, () => d.promise);
  assert.deepEqual(seen, [false, true]);
  startJob("w", null, () => Promise.resolve("ignored"));
  assert.deepEqual(seen, [false, true], "joining the running job changes nothing");
  d.resolve("ok");
  await job;
  assert.deepEqual(seen, [false, true, false]);
  const failed = deferred<string>();
  const f = startJob("w", null, () => failed.promise);
  failed.reject(new Error("x"));
  await assert.rejects(f);
  assert.deepEqual(seen, [false, true, false, true, false], "a failed run ends too");
  stop();
  await startJob("w", null, () => Promise.resolve("after"));
  assert.equal(seen.length, 5, "no calls after unsubscribing");
});
