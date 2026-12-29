<script lang="ts">
  // The report on the project screen (Sprint 6a, D-028; history and fraction selection since
  // Sprint 7a, D-030). Generate: the language, the fractions to include (all by default) and a
  // single "Generating report…" with the controls disabled; below, the history card lists every
  // report until the user deletes it (`ReportHistory`). The run outlives this component
  // (`jobs.ts`), so leaving the screen and coming back shows it again; after a page reload the
  // backend's run is adopted as a job (`adoptRun`) and the history is read again when it ends.
  import { onDestroy, onMount } from "svelte";
  import { api, asAppError, deviceTimeZone, utcOffsetMin, type AppError, type FractionCount, type ReportEstimate, type ReportInfo, type ReportResult } from "../api";
  import { lang, t, type Lang } from "../i18n.svelte";
  import { devlog, SPIKES } from "../devlog";
  import { pushBackHandler } from "../nav.svelte";
  import { isAndroid } from "../platform";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { adoptRun } from "./adopt";
  import { largeReport, largeReportKey } from "./large";
  import { runningJob, startJob } from "./jobs";
  import { canGenerate, hasChoice, selectedClosed, selectedCount, selectionArg, sync, toggle } from "./selection";
  import ReportHistory from "./ReportHistory.svelte";

  let { projectId, waiting = false, onerror }: { projectId: string; /** The plans are still being prepared (D-035): Generate waits for them. */ waiting?: boolean; onerror: (e: AppError) => void } = $props();

  let reportLang = $state<Lang>(lang());
  let generating = $state(false);
  let reports = $state<ReportInfo[]>([]);
  let loaded = $state(false);
  let skippedPhotos = $state(0);
  /** Spike builds only (the D-026 measurement builds read the timings off the screen). */
  let timings = $state<string | null>(null);
  /** The Fractions summary the chips come from, and which of them are chosen. */
  let summary = $state<FractionCount[]>([]);
  let selected = $state<Set<string>>(new Set());
  /** A Generate waiting for its estimate, and the question when the phone may lack the memory (D-034). */
  let checking = $state(false);
  let large = $state<ReportEstimate | null>(null);
  /** The screen was left: a Generate still waiting for its estimate is dropped, not started unasked. */
  let left = false;
  onDestroy(() => (left = true));
  // Back closes the question and stays on the project.
  $effect(() => {
    if (large) return pushBackHandler(() => ((large = null), true));
  });
  let summaryCodes: string[] | null = null;

  const choice = $derived(hasChoice(summary));
  const arg = $derived(selectionArg(summary, selected));
  const count = $derived(selectedCount(summary, selected));
  const closed = $derived(selectedClosed(summary, selected));
  const allOn = $derived(summary.length > 0 && summary.every((f) => selected.has(f.code)));

  async function loadHistory() {
    try {
      reports = await api.listReports(projectId);
    } catch (e) {
      onerror(asAppError(e));
    } finally {
      loaded = true;
    }
  }

  async function loadSummary() {
    try {
      summary = await api.fractionSummary(projectId);
      selected = sync(summary, selected, summaryCodes);
      summaryCodes = summary.map((f) => f.code);
    } catch (e) {
      onerror(asAppError(e));
    }
  }

  /** A job of this page, or an adopted backend run (which settles to `null`). */
  function follow(job: Promise<ReportResult | null>) {
    generating = true;
    job
      .then((r) => {
        if (!r) return;
        skippedPhotos = r.stats.skippedPhotos;
        const s = r.stats;
        const line = `report: ${r.report.pages} pages, ${r.report.bytes} B, total ${r.totalMs} ms · snapshots ${s.snapshotMs} ms · photos ${s.photoMs} ms · compile ${r.compileMs} ms · pdf ${r.pdfMs} ms · ${s.observations} obs · ${s.closed} closed · ${s.photos} photos · ${s.withoutSnapshot} without snapshot`;
        devlog(line);
        if (SPIKES) timings = line;
      })
      .catch((e) => onerror(asAppError(e)))
      .finally(() => {
        generating = runningJob(projectId) !== null;
        void loadHistory();
        void loadSummary();
      });
  }

  onMount(() => {
    void (async () => {
      // After a page reload the backend may be generating: adopt that run before looking.
      try {
        await adoptRun();
      } catch (e) {
        onerror(asAppError(e));
      }
      const running = runningJob<ReportResult | null, Lang>(projectId);
      if (running) {
        reportLang = running.info;
        follow(running.job);
      }
      await Promise.all([loadHistory(), loadSummary()]);
    })();
  });

  /** Generate was tapped: a report the phone may lack the memory for asks first. */
  async function askGenerate() {
    checking = true;
    const fractions = arg;
    try {
      large = await largeReport({ isAndroid, estimate: () => api.reportEstimate(projectId, fractions), warn: (e) => devlog(`report: no estimate (${asAppError(e).message})`) });
    } finally {
      checking = false;
    }
    if (!large && !left) generate();
  }

  function generate() {
    large = null;
    skippedPhotos = 0;
    timings = null;
    const l = reportLang;
    const fractions = arg;
    follow(startJob<ReportResult | null, Lang>(projectId, l, () => api.generateReport(projectId, l, deviceTimeZone(), utcOffsetMin(), fractions)));
  }

  const chipLabel = (code: string) => (code === "" ? t("observations.no_fraction") : code);
  const countLabel = (n: number) => (n === 1 ? t("observations.count_one") : t("observations.count", { count: n }));
</script>

<section class="card" aria-labelledby="report-heading">
  <h2 id="report-heading">{t("report.section")}</h2>
  {#if choice}
    <div class="fractions" role="group" aria-label={t("report.fractions_select")}>
      <span class="muted label">{t("report.fractions_select")}</span>
      <div class="chips">
        <button type="button" class="chip" class:on={allOn} aria-pressed={allOn} disabled={generating || checking} onclick={() => (selected = new Set(summary.map((f) => f.code)))}>{t("observations.all")}</button>
        {#each summary as f (f.code)}
          <button type="button" class="chip" class:on={selected.has(f.code)} aria-pressed={selected.has(f.code)} disabled={generating || checking} onclick={() => (selected = toggle(summary, selected, f.code))}>{chipLabel(f.code)}</button>
        {/each}
      </div>
      <p class="muted count" aria-live="polite">{selected.size === 0 ? t("report.nothing_selected") : closed > 0 ? t(closed === 1 ? "observations.open_closed_one" : "observations.open_closed", { open: count, closed }) : countLabel(count)}</p>
    </div>
  {/if}
  <div class="row controls">
    <label class="lang">
      <span class="muted">{t("report.language")}</span>
      <select bind:value={reportLang} disabled={generating || checking}>
        <option value="en">{t("lang.en")}</option>
        <option value="pt">{t("lang.pt")}</option>
      </select>
    </label>
    <button class="primary" onclick={askGenerate} disabled={generating || checking || waiting || !canGenerate(summary, selected)}>{t("report.generate")}</button>
  </div>
  {#if waiting}<p class="muted">{t("report.waiting_plans")}</p>{/if}
  {#if generating}
    <div class="progress" aria-live="polite">
      <progress aria-label={t("report.generating")}></progress>
      <span class="muted">{t("report.generating")}</span>
    </div>
  {/if}
  {#if skippedPhotos > 0}<p class="muted">{t("report.skipped_photos", { count: skippedPhotos })}</p>{/if}
  {#if timings}<p class="muted timings"><code>{timings}</code></p>{/if}
</section>

<ConfirmDialog
  open={large !== null}
  message={large ? t(largeReportKey(summary, selected), { open: large.open, photos: large.photos, closed: large.closed }) : ""}
  confirmLabel={t("report.generate_anyway")}
  onconfirm={generate}
  oncancel={() => (large = null)}
/>

<ReportHistory {projectId} {reports} {loaded} busy={generating} onchanged={loadHistory} {onerror} />

<style>
  h2 { margin-top: 0; }
  .controls { align-items: flex-end; }
  .lang { display: flex; flex-direction: column; align-items: flex-start; gap: 0.15rem; }
  .lang select { min-height: 44px; min-width: 4.5rem; }
  .fractions { margin-bottom: 0.5rem; }
  .label { display: block; margin-bottom: 0.25rem; }
  .chips { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  .chip { border-radius: 22px; max-width: 100%; overflow-wrap: anywhere; }
  .chip.on { background: #143c78; color: #fff; border-color: #143c78; }
  .count { margin: 0.4rem 0 0; }
  .progress { display: flex; flex-direction: column; gap: 0.25rem; margin-top: 0.5rem; }
  progress { width: 100%; height: 6px; }
  .timings { word-break: break-all; }
  .timings code { font-size: 11px; }
</style>
