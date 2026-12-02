// The app's own backend for `adoptBackendRun` (jobs.ts): `report_running` and a timer. The app root
// and the report card both call `adoptRun`, so a reloaded page counts the backend's run wherever it
// looks first (D-030).
import { api } from "../api";
import type { Lang } from "../i18n.svelte";
import { adoptBackendRun } from "./jobs";

const backend = {
  running: async () => {
    const run = await api.reportRunning();
    return run ? { projectId: run.projectId, lang: run.lang as Lang } : null;
  },
  sleep: (ms: number) => new Promise<void>((r) => setTimeout(r, ms)),
};

export const adoptRun = () => adoptBackendRun<Lang>(backend);
