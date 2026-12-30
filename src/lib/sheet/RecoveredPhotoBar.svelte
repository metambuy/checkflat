<script lang="ts">
  // Above every screen while a recovered photo waits for its observation (recovered.svelte.ts): says
  // so, and can delete it. Adding it is the observation sheet's question.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { t } from "../i18n.svelte";
  import { formatDateTime } from "../report/format";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { deleteRecovered, recoveredPhoto } from "./recovered.svelte";

  const r = $derived(recoveredPhoto());
  let asking = $state(false);
  function remove() {
    asking = false;
    if (r) void deleteRecovered(r).catch((e) => console.warn("[recovery] could not delete the photo", e));
  }
</script>

{#if r}
  <div class="bar" role="status">
    <img src={convertFileSrc(r.photo.path)} alt={t("recovered.title")} />
    <span class="grow">{t("recovered.bar", { date: formatDateTime(new Date(r.photo.takenAt)) })}</span>
    <button onclick={() => (asking = true)}>{t("common.delete")}</button>
  </div>
  <ConfirmDialog open={asking} message={t("recovered.delete_confirm")} confirmLabel={t("common.delete")} danger onconfirm={remove} oncancel={() => (asking = false)} />
{/if}

<style>
  .bar { display: flex; align-items: center; gap: 0.6rem; padding: 0.5rem 12px; background: #eef3fb; border-bottom: 1px solid #c5d3ea; font-size: 0.85rem; }
  img { width: 48px; height: 48px; flex: none; object-fit: cover; border-radius: 6px; }
</style>
