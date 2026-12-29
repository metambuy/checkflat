<script lang="ts">
  import { onMount } from "svelte";
  import { api, asAppError, ptToMm, type AppError, type Plan, type Project } from "../api";
  import { t } from "../i18n.svelte";
  import { go } from "../nav.svelte";
  import { listRoute } from "../list/rows";
  import { addressSaver, type SaveStatus } from "../addressSaver";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import ErrorBanner from "../components/ErrorBanner.svelte";
  import { isAndroid } from "../platform";
  import ExportCard from "../archive/ExportCard.svelte";
  import PreparePlans from "../archive/PreparePlans.svelte";
  import ReportCard from "../report/ReportCard.svelte";
  import VisitCard from "../visit/VisitCard.svelte";
  import FractionsCard from "./FractionsCard.svelte";
  import ImportPlanDialog from "./ImportPlanDialog.svelte";

  let { id }: { id: string } = $props();
  let project = $state<Project | null>(null);
  let plans = $state<Plan[]>([]);
  let error = $state<AppError | null>(null);
  let editingName = $state(false);
  let nameValue = $state("");
  let addressValue = $state("");
  let addressStatus = $state<SaveStatus>("idle");
  let importing = $state(false);
  let renamingPlan = $state<Plan | null>(null);
  let planTitle = $state("");
  let planToDelete = $state<Plan | null>(null);
  /** Null until known: Android exports the project, the computer prepares the plans of an imported one (D-035). */
  let android = $state<boolean | null>(null);
  let plansReady = $state(false);

  async function refresh() {
    try {
      project = await api.getProject(id);
      if (address.mayReplace()) addressValue = project.address; // never over unsaved or failed edits
      plans = await api.listPlans(id);
    } catch (e) {
      error = asAppError(e);
    }
  }
  let loaded = $state(false);
  onMount(async () => {
    android = await isAndroid(); // before the cards show, so Generate never appears ready too early
    await refresh();
    loaded = true;
  });

  async function saveName() {
    try { await api.renameProject(id, nameValue); editingName = false; await refresh(); } catch (e) { error = asAppError(e); }
  }
  /** Address saves itself: ~800 ms after typing stops, on blur and on Enter (addressSaver.ts). */
  const address = addressSaver({
    get: () => addressValue,
    stored: () => project?.address ?? null,
    put: async (value) => { project = await api.updateProjectAddress(id, value); },
    status: (s) => (addressStatus = s),
    error: (e) => (error = asAppError(e)),
  });
  // Leaving the screen (Back, Escape, opening a plan) saves an edit still waiting for typing to stop.
  onMount(() => () => { void address.flush(); });
  async function savePlanTitle() {
    if (!renamingPlan) return;
    try { await api.renamePlan(renamingPlan.id, planTitle); renamingPlan = null; await refresh(); } catch (e) { error = asAppError(e); }
  }
  async function deletePlan() {
    if (!planToDelete) return;
    const plan = planToDelete;
    planToDelete = null;
    try { await api.deletePlan(plan.id); await refresh(); } catch (e) { error = asAppError(e); }
  }
</script>

<section class="container">
  <button class="plain back" onclick={() => go({ name: "projects" })}>← {t("nav.back")}</button>
  <ErrorBanner {error} ondismiss={() => (error = null)} />
  {#if project}
    <header class="card">
      {#if editingName}
        <form onsubmit={(e) => { e.preventDefault(); saveName(); }}>
          <input bind:value={nameValue} required autocomplete="off" />
          <div class="actions">
            <button type="button" onclick={() => (editingName = false)}>{t("common.cancel")}</button>
            <button type="submit" class="primary">{t("common.save")}</button>
          </div>
        </form>
      {:else}
        <div class="head">
          <h1 class="fit">{project.name}</h1>
          <div class="btns">
            <button onclick={() => { nameValue = project!.name; editingName = true; }}>{t("common.rename")}</button>
            <button onclick={() => go({ name: "projectSettings", id })}>{t("common.settings")}</button>
          </div>
        </div>
      {/if}
      <label>
        <span class="row">{t("projects.address")}<span class="status {addressStatus}" aria-live="polite">{addressStatus === "saving" ? t("common.saving") : addressStatus === "saved" ? `✓ ${t("common.saved")}` : addressStatus === "error" ? t("common.save_failed") : ""}</span></span>
        <input
          bind:value={addressValue}
          placeholder={t("project.address_placeholder")}
          oninput={address.input}
          onblur={address.save}
          onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); void address.save(); } }}
          autocomplete="off"
        />
      </label>
    </header>

    <VisitCard projectId={id} onerror={(e) => (error = e)} />

    <FractionsCard projectId={id} onerror={(e) => (error = e)} />

    {#if loaded && android === false}<PreparePlans {plans} ondone={() => (plansReady = true)} />{/if}

    <ReportCard projectId={id} waiting={android === false && !plansReady} onerror={(e) => (error = e)} />

    {#if android}<ExportCard projectId={id} onerror={(e) => (error = e)} />{/if}

    <div class="card">
      <button class="plain observations" onclick={() => go(listRoute(id))}><strong>{t("observations.title")}</strong></button>
    </div>

    <div class="card">
      <div class="head">
        <h2 class="fit">{t("project.plans")}</h2>
        <button class="primary" onclick={() => (importing = true)}>{t("project.import_plan")}</button>
      </div>
    {#if plans.length === 0}
      <p class="muted">{t("project.plans_empty")}</p>
    {:else}
      <ul class="list">
        {#each plans as plan (plan.id)}
          <li class="plan row">
            {#if renamingPlan?.id === plan.id}
              <form class="grow" onsubmit={(e) => { e.preventDefault(); savePlanTitle(); }}>
                <input bind:value={planTitle} required autocomplete="off" />
                <div class="actions">
                  <button type="button" onclick={() => (renamingPlan = null)}>{t("common.cancel")}</button>
                  <button type="submit" class="primary">{t("common.save")}</button>
                </div>
              </form>
            {:else}
              <button class="plain fit" onclick={() => go({ name: "plan", projectId: id, planId: plan.id })}>
                <strong>{plan.title}</strong>
                <span class="muted">{t("plan.size", { width: ptToMm(plan.widthPt), height: ptToMm(plan.heightPt) })}</span>
              </button>
              <div class="btns">
                <button onclick={() => { renamingPlan = plan; planTitle = plan.title; }}>{t("common.rename")}</button>
                <button class="danger" onclick={() => (planToDelete = plan)}>{t("common.delete")}</button>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    </div>
  {:else}
    <p class="muted">{t("common.loading")}</p>
  {/if}

  {#if importing}
    <ImportPlanDialog projectId={id} onimported={(p) => { importing = false; go({ name: "plan", projectId: id, planId: p.id }); }} onclose={() => (importing = false)} />
  {/if}
  <ConfirmDialog
    open={planToDelete !== null}
    message={planToDelete ? t("plan.delete_confirm", { title: planToDelete.title }) : ""}
    confirmLabel={t("common.delete")}
    danger
    onconfirm={deletePlan}
    oncancel={() => (planToDelete = null)}
  />
</section>

<style>
  .status { font-size: 12px; margin-left: 0.5rem; color: #666; }
  .status.saved { color: #2e7d32; }
  .status.error { color: #b3261e; }
  .observations { justify-content: center; width: 100%; }
  /* Long names wrap inside their own column and the buttons drop below them instead of sitting on
     top of the text (Martín's Xiaomi: "Nuance Alvalade" under Renomear, "Importar planta" over the
     Observações card). Each section is one card and its buttons stay inside it. */
  .head { display: flex; flex-wrap: wrap; align-items: center; gap: 0.25rem 0.5rem; }
  .head h1, .head h2 { margin: 0.25rem 0; }
  .plan { padding: 0.5rem 0; border-top: 1px solid #e3e3e3; }
  .plan:first-child { border-top: none; }
</style>
