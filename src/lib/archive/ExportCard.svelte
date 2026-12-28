<script lang="ts">
  // "Exportar" on the project screen (Android, Sprint 8b, D-035): the project as one file for the
  // computer. It fixes the project's numbers, so it asks first. The run is a job like a report's
  // (`jobs.ts`): it outlives the screen, and Back on Projects does not end the app meanwhile. Guardar
  // comes first: a project with photos is often over the size e-mail takes.
  import { onMount } from "svelte";
  import { api, asAppError, type AppError, type Exported } from "../api";
  import { lang, t } from "../i18n.svelte";
  import { pushBackHandler } from "../nav.svelte";
  import { formatSize } from "../report/format";
  import { runningJob, startJob } from "../report/jobs";
  import { localToday } from "../visit/gate";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";

  let { projectId, onerror }: { projectId: string; onerror: (e: AppError) => void } = $props();

  let asking = $state(false);
  let exporting = $state(false);
  let done = $state<Exported | null>(null);
  /** Guardar or Partilhar in flight. */
  let handing = $state(false);
  let saved = $state(false);
  const key = () => `export:${projectId}`;

  $effect(() => {
    if (asking) return pushBackHandler(() => ((asking = false), true));
  });

  function follow(job: Promise<Exported>) {
    exporting = true;
    job
      .then((e) => (done = e))
      .catch((e) => onerror(asAppError(e)))
      .finally(() => (exporting = false));
  }
  onMount(() => {
    const running = runningJob<Exported, null>(key());
    if (running) follow(running.job);
  });

  function start() {
    asking = false;
    done = null;
    saved = false;
    follow(startJob(key(), null, () => api.exportProject(projectId, localToday())));
  }

  async function hand(action: "save" | "share") {
    if (!done) return;
    handing = true;
    saved = false;
    try {
      if (action === "save") saved = await api.saveExport(projectId, done.id);
      else await api.shareExport(projectId, done.id, t("archive.share_title"));
    } catch (e) {
      const err = asAppError(e);
      if (err.code === "archive_gone") done = null;
      onerror(err);
    } finally {
      handing = false;
    }
  }
</script>

<section class="card" aria-labelledby="export-heading">
  <h2 id="export-heading">{t("archive.export_section")}</h2>
  <p class="muted hint">{t("archive.export_hint")}</p>
  <button onclick={() => (asking = true)} disabled={exporting || handing}>{t("archive.export")}</button>
  {#if exporting}
    <div class="progress" aria-live="polite">
      <progress aria-label={t("archive.exporting")}></progress>
      <span class="muted">{t("archive.exporting")}</span>
    </div>
  {/if}
  {#if done}
    <div class="done" aria-live="polite">
      <p class="name">{done.name} · {formatSize(done.bytes, lang())}</p>
      {#if done.missingPhotos > 0}<p class="muted">{t("archive.export_missing", { count: done.missingPhotos })}</p>{/if}
      <div class="row">
        <button class="primary" onclick={() => hand("save")} disabled={handing}>{t("common.save")}</button>
        <button onclick={() => hand("share")} disabled={handing}>{t("report.share")}</button>
      </div>
      {#if saved}<p class="muted">✓ {t("common.saved")}</p>{/if}
    </div>
  {/if}
</section>

<ConfirmDialog open={asking} message={t("archive.export_confirm")} confirmLabel={t("archive.export")} onconfirm={start} oncancel={() => (asking = false)} />

<style>
  h2 { margin-top: 0; }
  .hint { margin: 0 0 0.5rem; }
  .progress { display: flex; flex-direction: column; gap: 0.25rem; margin-top: 0.5rem; }
  progress { width: 100%; height: 6px; }
  .done { margin-top: 0.75rem; }
  .name { margin: 0 0 0.5rem; overflow-wrap: anywhere; }
</style>
