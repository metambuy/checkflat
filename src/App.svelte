<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "./lib/api";
  import { loadLang, t } from "./lib/i18n.svelte";
  import { pendingCaptures, stagePath } from "./lib/photoSource";
  import { DRAFT_KEY, recoverDraft } from "./lib/sheet/draft";
  import { offerRecovered } from "./lib/sheet/recovered.svelte";
  import RecoveredPhotoBar from "./lib/sheet/RecoveredPhotoBar.svelte";
  import { onBackButtonPress } from "@tauri-apps/api/app";
  import type { PluginListener } from "@tauri-apps/api/core";
  import { back, go, screen } from "./lib/nav.svelte";
  import { watchRunning } from "./lib/report/jobs";
  import { adoptRun } from "./lib/report/adopt";
  import LanguageSwitch from "./lib/components/LanguageSwitch.svelte";
  import ProjectsScreen from "./lib/screens/ProjectsScreen.svelte";
  import ProjectScreen from "./lib/screens/ProjectScreen.svelte";
  import ProjectSettingsScreen from "./lib/screens/ProjectSettingsScreen.svelte";
  import PlanScreen from "./lib/screens/PlanScreen.svelte";
  import ObservationListScreen from "./lib/screens/ObservationListScreen.svelte";
  // Dev screen only in spike builds (see lib/devlog.ts). Kept inline so the bundler folds it and a
  // normal release bundle drops the Dev chunk (an imported constant is not folded).
  const SPIKES = import.meta.env.DEV || import.meta.env.VITE_SPIKES === "1";
  const devScreen = SPIKES ? import("./lib/dev/DevScreen.svelte") : null;

  let ready = $state(false);
  onMount(async () => {
    await loadLang();
    // An observation sheet that was open when Android killed the app comes back, with the photo
    // that was being taken behind the camera (Sprint 3b, D-007 a). A photo taken for another form is
    // offered to the user instead (D-036).
    try {
      const { draft: d, waiting } = await recoverDraft({
        loadRaw: () => api.getSetting(DRAFT_KEY),
        captures: pendingCaptures,
        stage: stagePath,
        existingTokens: (tokens) => api.existingStagedPhotos(tokens),
        targetExists: async (d) => {
          try {
            const plan = await api.getPlan(d.planId);
            if (plan.projectId !== d.projectId) return false;
            if (d.mode === "edit") return (await api.listPins(d.planId)).some((o) => o.id === d.observationId);
            return true;
          } catch {
            return false; // plan deleted since
          }
        },
        clear: () => api.setSetting(DRAFT_KEY, ""),
        now: () => Date.now(),
      });
      if (d) go({ name: "plan", projectId: d.projectId, planId: d.planId, recovered: d });
      void offerRecovered(waiting);
    } catch (e) {
      console.warn("[recovery] skipped", e);
    }
    ready = true;
  });
  const s = $derived(screen());

  // Android system back: listen only below the root. With a listener registered Tauri never lets
  // Back leave the app, so on the projects list the platform default (close/background) applies.
  // Except during a report run (D-029): closing the app there ends the process and the run, so
  // Back at the root sends the app to the background instead, as Home does, and the run goes on.
  // `watchRunning` counts the jobs of this page; after a page reload (an activity recreated in a
  // living process) the backend may still be generating, so that run is adopted as a job too
  // (D-030: otherwise Back on Projects would close the app and end the run).
  let reportRunning = $state(false);
  onMount(() => {
    void adoptRun().catch((e) => console.warn("[report] could not ask the backend for a run", e));
    return watchRunning((r) => (reportRunning = r));
  });
  let backListener: Promise<PluginListener> | null = null;
  $effect(() => {
    const platformBack = s.name === "projects" && !reportRunning;
    if (!platformBack && !backListener) {
      const onBack = () => {
        if (!back()) void api.appToBackground().catch(() => {});
      };
      backListener = onBackButtonPress(onBack).catch(() => null as unknown as PluginListener); // desktop: no-op
    } else if (platformBack && backListener) {
      const l = backListener;
      backListener = null;
      void l.then((x) => x?.unregister());
    }
  });
</script>

<header>
  <button class="plain brand" onclick={() => go({ name: "projects" })}>{t("app.title")}</button>
  <span class="grow"></span>
  {#if SPIKES}
    <button class="dev" onclick={() => go({ name: "dev" })}>{t("nav.dev")}</button>
  {/if}
  <LanguageSwitch />
</header>
<RecoveredPhotoBar />

<main>
  {#if !ready}
    <p class="muted container">{t("common.loading")}</p>
  {:else if s.name === "projects"}
    <ProjectsScreen />
  {:else if s.name === "project"}
    {#key s.id}<ProjectScreen id={s.id} />{/key}
  {:else if s.name === "projectSettings"}
    {#key s.id}<ProjectSettingsScreen id={s.id} />{/key}
  {:else if s.name === "plan"}
    {#key s.planId}<PlanScreen projectId={s.projectId} planId={s.planId} recovered={s.recovered ?? null} focusId={s.focusId ?? null} />{/key}
  {:else if s.name === "observations"}
    {#key s.projectId}<ObservationListScreen route={s} />{/key}
  {:else if devScreen}
    {#await devScreen then m}<m.default />{/await}
  {/if}
</main>

<style>
  header {
    display: flex; align-items: center; gap: 0.5rem; padding: 0.5rem 0.75rem;
    padding-top: max(0.5rem, env(safe-area-inset-top)); background: #143c78; color: #fff;
  }
  .brand { color: #fff; font-weight: 700; font-size: 1.1rem; padding: 0.3rem 0.2rem; }
  .dev { background: #1f4f96; color: #fff; border-color: #2f62ac; }
  main { flex: 1; min-height: 0; position: relative; overflow: auto; }
</style>
