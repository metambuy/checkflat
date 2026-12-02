<script lang="ts">
  // The project screen's Fractions section (Sprint 7a, D-030): one project per building, its
  // apartments as sub-items. Each fraction with its open observations ("Sem fração" first, only when
  // such observations exist); a tap opens the observation list filtered to that fraction.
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
</script>

{#if loaded && rows.length > 0}
  <section class="card" aria-labelledby="fractions-heading">
    <h2 id="fractions-heading">{t("project.fractions")}</h2>
    <ul class="list">
      {#each rows as f (f.code)}
        <li>
          <button type="button" class="plain item" onclick={() => go(listRoute(projectId, null, f.code))}>
            <strong class="code">{f.code === "" ? t("observations.no_fraction") : f.code}</strong>
            <span class="muted">{countLabel(f.count)}</span>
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
