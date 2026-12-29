<script lang="ts">
  // "Importar projeto" on the Projects screen (desktop, Sprint 8b, D-035): the file picker → what the
  // file holds → import; for a project that is already here, Substituir (asks again) or Criar cópia.
  // The backend checks the whole file before it says anything, and a refused file changes nothing.
  import { onMount } from "svelte";
  import { api, asAppError, type AppError, type ArchivePreview, type ImportChoice } from "../api";
  import { t } from "../i18n.svelte";
  import { pushBackHandler } from "../nav.svelte";
  import { formatDateTime } from "../report/format";
  import { pickArchive } from "./pick";
  import ErrorBanner from "../components/ErrorBanner.svelte";

  let { onimported, onclose }: { onimported: (projectId: string) => void; onclose: () => void } = $props();

  let preview = $state<ArchivePreview | null>(null);
  let replacing = $state(false);
  let importing = $state(false);
  let error = $state<AppError | null>(null);
  let closed = false;
  let box = $state<HTMLDivElement | null>(null);

  async function pick() {
    error = null;
    try {
      const picked = await pickArchive({ pick: () => api.pickProjectArchive(t("archive.import")), closed: () => closed, discard: api.discardProjectArchive });
      if (picked === "closed") return;
      preview = picked;
      if (!preview) onclose();
    } catch (e) {
      error = asAppError(e);
    }
  }

  async function run(choice: ImportChoice) {
    if (!preview || importing) return;
    importing = true;
    error = null;
    try {
      onimported(await api.importProject(preview.token, choice, choice === "copy" ? t("archive.copy_name", { name: preview.name }) : null));
    } catch (e) {
      error = asAppError(e);
      replacing = false;
      importing = false;
    }
  }

  function cancel() {
    if (importing) return;
    if (preview) void api.discardProjectArchive(preview.token).catch(() => {}); // the sweep takes it otherwise
    onclose();
  }

  /** Back and Escape: one step back, and nothing while it imports. */
  function stepBack() {
    if (replacing && !importing) replacing = false;
    else cancel();
  }

  onMount(() => {
    void pick();
    const popBack = pushBackHandler(() => (stepBack(), true));
    return () => {
      closed = true;
      popBack();
    };
  });
  // The pressed button goes away with each step: the focus stays in the dialog.
  $effect(() => {
    void [preview, replacing, importing];
    box?.focus();
  });
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && !e.defaultPrevented) { e.preventDefault(); stepBack(); } }} />

<div class="backdrop" role="presentation">
  <div bind:this={box} class="dialog" role="dialog" aria-modal="true" aria-labelledby="import-heading" tabindex="-1">
    <h2 id="import-heading">{t("archive.import")}</h2>
    <ErrorBanner {error} ondismiss={() => (error = null)} />
    {#if !preview}
      {#if error}
        <div class="actions"><button onclick={cancel}>{t("common.cancel")}</button><button class="primary" onclick={pick}>{t("archive.pick_again")}</button></div>
      {:else}
        <p class="muted" aria-live="polite">{t("archive.checking")}</p>
      {/if}
    {:else}
      <p class="name"><strong>{preview.name}</strong></p>
      <p class="muted">{t("archive.exported_at", { date: formatDateTime(new Date(preview.exportedAt)) })}<br />{t("archive.contents", { ...preview.counts })}</p>
      {#if preview.missingPhotos > 0}<p class="muted">{t("archive.import_missing", { count: preview.missingPhotos })}</p>{/if}
      {#if importing}
        <progress aria-label={t("archive.importing")}></progress>
        <p class="muted" aria-live="polite">{t("archive.importing")}</p>
      {:else if replacing}
        {#if preview.existing?.newerHere}<p class="warn"><strong>{t("archive.newer_here")}</strong></p>{/if}
        <p>{t("archive.replace_confirm")}</p>
        <div class="actions">
          <button onclick={() => (replacing = false)}>{t("common.cancel")}</button>
          <button class="danger" onclick={() => run("replace")}>{t("archive.replace")}</button>
        </div>
      {:else if preview.existing}
        <p>{t("archive.already_here")}</p>
        <div class="actions wrap">
          <button onclick={cancel}>{t("common.cancel")}</button>
          <button onclick={() => run("copy")}>{t("archive.copy")}</button>
          <button class="primary" onclick={() => (replacing = true)}>{t("archive.replace")}</button>
        </div>
      {:else}
        <div class="actions">
          <button onclick={cancel}>{t("common.cancel")}</button>
          <button class="primary" onclick={() => run("new")}>{t("import.confirm")}</button>
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  h2 { margin: 0 0 0.5rem; font-size: 1.1rem; }
  .name { margin: 0; overflow-wrap: anywhere; }
  .warn { color: #b3261e; }
  .wrap { flex-wrap: wrap; }
  progress { width: 100%; height: 6px; }
</style>
