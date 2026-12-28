<script lang="ts">
  // Brings the tiles of the project's plans up to date on the computer (`prepare.ts`). Leaving the
  // screen pauses it; it goes on from the last finished level the next time.
  import { onMount } from "svelte";
  import { api, type Plan } from "../api";
  import { t } from "../i18n.svelte";
  import { ensureTiles, isComplete } from "../viewer/tiles";
  import { preparePlans, type PrepareProgress } from "./prepare";

  let { plans, ondone }: { plans: Plan[]; ondone: () => void } = $props();
  let progress = $state<PrepareProgress | null>(null);
  let failed = $state<Plan[]>([]);
  // A plan deleted meanwhile did not fail.
  const shown = $derived(failed.filter((f) => plans.some((p) => p.id === f.id)));

  onMount(() => {
    let left = false;
    void preparePlans([...plans], {
      complete: async (p) => isComplete((await api.planTilesInfo(p.id)).manifest),
      prepare: (p, onPercent) => ensureTiles(p, { onProgress: (x) => onPercent(x.total ? Math.floor((x.done / x.total) * 100) : 0), cancelled: () => left }),
      onProgress: (p) => (progress = p),
      cancelled: () => left,
    }).then((f) => {
      if (left) return;
      progress = null;
      failed = f;
      ondone();
    });
    return () => (left = true);
  });
</script>

{#if progress}
  <div class="card" aria-live="polite">
    <progress max="100" value={progress.percent} aria-label={t("archive.preparing_plans")}></progress>
    <span class="muted">{t("archive.preparing", { index: progress.index, total: progress.total, percent: progress.percent })}</span>
  </div>
{:else if shown.length > 0}
  <p class="card warn">{t("archive.prepare_failed", { titles: shown.map((p) => p.title).join(", ") })}</p>
{/if}

<style>
  progress { width: 100%; height: 6px; }
  .warn { overflow-wrap: anywhere; }
</style>
