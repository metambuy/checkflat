<script lang="ts">
  // The project screen's Fractions section (Sprint 7a, D-030): one project per building, its
  // apartments as sub-items. Each fraction with its open observations and, since Sprint 7c, its closed
  // ones ("Sem fração" first, only when it has observations); a tap opens the observation list
  // filtered to that fraction (to its resolved ones when it has only those).
  import { onMount } from "svelte";
  import { api, asAppError, type AppError, type FractionCount } from "../api";
  import { t } from "../i18n.svelte";
  import { go } from "../nav.svelte";
  import { listRoute } from "../list/rows";

  let { projectId, onerror }: { projectId: string; onerror: (e: AppError) => void } = $props();
  let rows = $state<FractionCount[]>([]);
  let loaded = $state(false);

  onMount(() => {
    api
      .fractionSummary(projectId)
      .then((r) => (rows = r))
      .catch((e) => onerror(asAppError(e)))
      .finally(() => (loaded = true));
  });

  const countLabel = (n: number) => (n === 1 ? t("observations.count_one") : t("observations.count", { count: n }));
  const label = (f: FractionCount) => (f.closed > 0 ? t(f.closed === 1 ? "observations.open_closed_one" : "observations.open_closed", { open: f.count, closed: f.closed }) : countLabel(f.count));
</script>

{#if loaded && rows.length > 0}
  <section class="card" aria-labelledby="fractions-heading">
    <h2 id="fractions-heading">{t("project.fractions")}</h2>
    <ul class="list">
      {#each rows as f (f.code)}
        <li>
          <button type="button" class="plain item" onclick={() => go(listRoute(projectId, null, f.code, 0, f.count === 0 && f.closed > 0 ? "resolved" : "open"))}>
            <strong class="code">{f.code === "" ? t("observations.no_fraction") : f.code}</strong>
            <span class="muted">{label(f)}</span>
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  h2 { margin-top: 0; }
  li + li { border-top: 1px solid #e3e3e3; }
  /* A whole row is the tap target; the code and its count sit on one line when they fit. */
  .item { width: 100%; min-height: 44px; flex-direction: row; align-items: center; justify-content: space-between; gap: 0.75rem; flex-wrap: wrap; }
  .code { min-width: 0; overflow-wrap: anywhere; }
</style>
