<script lang="ts">
  // The project screen's visit card (D-032): the open visit (else the latest) with the follow-up
  // counts, and Start / Edit / End / Cancel. What is still open when a visit ends carries over to the
  // next one by itself: ending is the only action.
  import { onMount } from "svelte";
  import { api, asAppError, type AppError, type VisitStatus } from "../api";
  import { t } from "../i18n.svelte";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { localToday, longDate } from "./gate";
  import VisitStartDialog from "./VisitStartDialog.svelte";

  let { projectId, onerror }: { projectId: string; onerror: (e: AppError) => void } = $props();

  let status = $state<VisitStatus | null>(null);
  let starting = $state(false);
  let editing = $state(false);
  let ending = $state(false);
  let discarding = $state(false);

  async function load() {
    try {
      status = await api.getVisitStatus(projectId);
    } catch (e) {
      onerror(asAppError(e));
    }
  }
  onMount(load);

  const visit = $derived(status?.visit ?? null);
  const isOpen = $derived(visit !== null && visit.closedAt === null);
  /** Nothing recorded in it yet: it can be cancelled (the backend also refuses when a photo was taken in it). */
  const empty = $derived(status !== null && status.newHere === 0 && status.resolvedHere === 0);

  async function end() {
    ending = false;
    if (!visit) return;
    try {
      await api.closeVisit(visit.id);
    } catch (e) {
      onerror(asAppError(e));
    }
    await load();
  }
  async function discard() {
    discarding = false;
    if (!visit) return;
    try {
      await api.discardVisit(visit.id);
    } catch (e) {
      onerror(asAppError(e));
    }
    await load();
  }
  const endMessage = (open: number, number: number) =>
    open === 0 ? t("visit.end_confirm_none", { number }) : open === 1 ? t("visit.end_confirm_one", { number }) : t("visit.end_confirm", { number, count: open });
</script>

<section class="card" aria-labelledby="visit-heading">
  <h2 id="visit-heading">{t("visit.title")}</h2>
  {#if status === null}
    <p class="muted">{t("common.loading")}</p>
  {:else if visit === null}
    <p class="muted">{t("visit.none")}</p>
    <div class="actions"><button class="primary" onclick={() => (starting = true)}>{t("visit.start")}</button></div>
  {:else}
    <p class="line">
      <strong>{t("visit.heading", { number: visit.number, date: longDate(visit.date) })}</strong>
      <span class="tag" class:open={isOpen}>{isOpen ? t("visit.open_tag") : t("visit.closed_tag")}</span>
    </p>
    {#if visit.attendees}<p class="muted attendees">{t("visit.attendees")}: {visit.attendees}</p>{/if}
    <ul class="counts">
      <li>{t("visit.carried", { count: status.carriedOpen })}</li>
      <li>{t("visit.new_here", { count: status.newHere })}</li>
      <li>{t("visit.resolved_here", { count: status.resolvedHere })}</li>
      <li><strong>{t("visit.open_total", { count: status.openTotal })}</strong></li>
    </ul>
    <div class="actions">
      <button onclick={() => (editing = true)}>{t("visit.edit")}</button>
      {#if isOpen}
        {#if empty}<button onclick={() => (discarding = true)}>{t("visit.discard")}</button>{/if}
        <button class="primary" onclick={() => (ending = true)}>{t("visit.end")}</button>
      {:else}
        <button class="primary" onclick={() => (starting = true)}>{t("visit.start")}</button>
      {/if}
    </div>
  {/if}
</section>

{#if starting}
  <VisitStartDialog {projectId} today={localToday()} onsaved={() => { starting = false; void load(); }} onclose={() => (starting = false)} />
{/if}
{#if editing && visit}
  <VisitStartDialog {projectId} today={localToday()} {visit} onsaved={() => { editing = false; void load(); }} onclose={() => (editing = false)} />
{/if}
<ConfirmDialog open={ending && visit !== null} message={visit && status ? endMessage(status.openTotal, visit.number) : ""} confirmLabel={t("visit.end")} onconfirm={end} oncancel={() => (ending = false)} />
<ConfirmDialog open={discarding && visit !== null} message={visit ? t("visit.discard_confirm", { number: visit.number }) : ""} confirmLabel={t("visit.discard")} danger onconfirm={discard} oncancel={() => (discarding = false)} />

<style>
  h2 { margin-top: 0; }
  .line { display: flex; flex-wrap: wrap; align-items: center; gap: 0.25rem 0.5rem; margin: 0.25rem 0; }
  .tag { font-size: 11px; padding: 1px 8px; border-radius: 10px; background: #e8e8e8; color: #555; }
  .tag.open { background: #e3f1e4; color: #1b5e20; }
  .attendees { margin: 0.25rem 0; overflow-wrap: anywhere; }
  .counts { margin: 0.4rem 0; padding-left: 1.1rem; font-size: 14px; }
  .actions { flex-wrap: wrap; }
</style>
