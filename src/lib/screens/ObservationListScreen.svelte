<script lang="ts">
  // The observation list (M7): the project's observations, newest first, each with its first photo
  // (and the shapes drawn on it), ref, fraction, plan and the first line of the description. Since
  // Sprint 7c (D-032) the status chips choose Open (the default), Resolved or New in this visit, a
  // row has Resolve / Reopen beside it, and the fraction filter narrows any of them; a tap opens that plan with the pin selected and
  // centred (PlanScreen `focusId`). The route carries the filter and the scroll position, so Back
  // from a plan opened out of the list returns here as it was left (routes.ts, D-027). The list
  // scrolls in its own box (the shared <main> scrolls every screen) with fixed-height rows, so a
  // restored scrollTop lands on the same rows. Thumbnails are small derived files (D-027): a row
  // without one yet shows a grey placeholder and the page asks for the missing ones a few at a time,
  // top rows first, so the list is never held up by image work; only the rows shown are asked for,
  // so a long history of resolved observations costs nothing until it is opened.
  import { onMount, tick, untrack } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { api, asAppError, type AppError, type Fraction, type ObservationRow, type VisitStatus } from "../api";
  import { t } from "../i18n.svelte";
  import { back, go } from "../nav.svelte";
  import type { ObservationsScreen, StatusFilter } from "../routes";
  import { descriptionStart, filterRows, fractionChips, planFromList, reopenedFrom, rowAction, statusCounts, statusRows, thumbBatches, withThumbs } from "../list/rows";
  import Icon from "../components/Icon.svelte";
  import VisitGate from "../visit/VisitGate.svelte";
  import ReopenAsk from "../visit/ReopenAsk.svelte";
  import { reopenFlow } from "../visit/reopen";
  import ShapesOverlay from "../annotate/ShapesOverlay.svelte";
  import ErrorBanner from "../components/ErrorBanner.svelte";
  import { devlog } from "../devlog";

  let { route }: { route: ObservationsScreen } = $props();

  let rows = $state<ObservationRow[]>([]);
  let fractions = $state<Fraction[]>([]);
  let filter = $state<string | null>(untrack(() => route.filter));
  let status = $state<StatusFilter>(untrack(() => route.status));
  let vstatus = $state<VisitStatus | null>(null);
  let visitGate = $state<VisitGate | null>(null);
  let reopenAsk = $state<ReopenAsk | null>(null);
  let busyId = $state<string | null>(null);
  let loaded = $state(false);
  let error = $state<AppError | null>(null);
  let scroller = $state<HTMLDivElement | null>(null);
  /** Natural sizes of the thumbnails' images, for their overlays. */
  let sizes = $state<Record<string, { w: number; h: number }>>({});

  const chips = $derived(fractionChips(fractions.map((f) => f.code), rows));
  /** The open visit's id (what Reopen needs) and the visit "new" means: the open one, else the latest. */
  const openVisitId = $derived(vstatus?.visit && vstatus.visit.closedAt === null ? vstatus.visit.id : null);
  const currentVisitId = $derived(vstatus?.visit?.id ?? null);
  const counts = $derived(statusCounts(rows, currentVisitId));
  const shown = $derived(filterRows(statusRows(rows, status, currentVisitId), filter));

  onMount(() => {
    const opened = performance.now();
    (async () => {
      try {
        [rows, fractions, vstatus] = await Promise.all([api.listObservations(route.projectId), api.listFractions(route.projectId), api.getVisitStatus(route.projectId)]);
        // A remembered filter whose fraction is gone would show nothing and no chip to leave it.
        if (filter !== null && !chips.includes(filter)) filter = null;
        loaded = true;
        await tick();
        if (scroller) scroller.scrollTop = route.scrollTop;
        devlog(`list: ${rows.length} rows shown ${(performance.now() - opened).toFixed(0)} ms after opening, ${rows.filter((r) => r.thumbPath !== null).length} with a thumbnail`);
      } catch (e) {
        error = asAppError(e);
        loaded = true;
      }
    })();
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) back();
    };
    window.addEventListener("keydown", key);
    return () => {
      alive = false; // stops asking for thumbnails once the screen is gone
      window.removeEventListener("keydown", key);
    };
  });

  let alive = true;
  // Thumbnails of the rows shown, again whenever the status or the fraction changes. Runs are
  // chained, so two never ask for the same photo at once, and a run that is no longer the latest
  // stops after its batch.
  let latest = 0;
  let chain: Promise<void> = Promise.resolve();
  $effect(() => {
    if (!loaded) return;
    void status;
    void filter;
    untrack(() => {
      const mine = ++latest;
      chain = chain.then(() => fillThumbnails(mine));
    });
  });
  /** One batch at a time: each result fills its rows in; a failed batch leaves its placeholders. */
  async function fillThumbnails(mine: number) {
    const t0 = performance.now();
    let made = 0;
    for (const batch of thumbBatches(shown)) {
      if (!alive || mine !== latest) return;
      try {
        const ready = await api.ensureThumbnails(route.projectId, batch);
        if (!alive) return;
        rows = withThumbs(rows, ready);
        made += ready.length;
      } catch (e) {
        console.warn("[list] thumbnails skipped", e);
      }
    }
    if (made > 0) devlog(`list: ${made} thumbnails made in ${(performance.now() - t0).toFixed(0)} ms`);
  }

  function sized(id: string, e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    sizes = { ...sizes, [id]: { w: img.naturalWidth, h: img.naturalHeight } };
  }

  /** Open the row's plan on its pin; Back returns here with this filter and scroll position. */
  function open(row: ObservationRow) {
    go(planFromList(route, row, filter, scroller?.scrollTop ?? 0, status));
  }

  /** The visit that is open now (after the gate may have started one), for the numbers the rows show. */
  async function refreshVisit() {
    try {
      vstatus = await api.getVisitStatus(route.projectId);
    } catch (e) {
      error = asAppError(e);
    }
  }

  /** Resolve / Reopen: the saved observation's state goes into the row; the row then leaves or enters the shown set by itself. */
  async function toggleRow(row: ObservationRow, action: "resolve" | "reopen") {
    if (busyId !== null) return;
    busyId = row.id;
    try {
      const saved = await (action === "resolve" ? api.resolveObservation(row.id) : api.reopenObservation(row.id));
      await refreshVisit();
      rows = rows.map((r) => (r.id === row.id ? { ...r, resolvedVisitId: saved.resolvedVisitId, resolvedVisitNumber: saved.resolvedVisitNumber, resolvedVisitDate: saved.resolvedVisitDate, resolvedAt: saved.resolvedAt, updatedAt: saved.updatedAt } : r));
    } catch (e) {
      error = asAppError(e);
      await refreshVisit();
    } finally {
      busyId = null;
    }
  }
  function rowTapped(row: ObservationRow, action: "resolve" | "reopen" | "reopen_earlier") {
    if (action === "resolve") {
      void visitGate?.run(() => toggleRow(row, "resolve"));
      return;
    }
    // Reopen in the visit that resolved it is an undo; from an earlier visit: question, gate, reopen (D-033).
    void reopenFlow(action, {
      confirm: () => (reopenAsk ? reopenAsk.ask({ ref: row.ref, visitNumber: row.resolvedVisitNumber, visitDate: row.resolvedVisitDate }) : Promise.resolve(true)),
      gate: async (go) => void (await visitGate?.run(go)),
      reopen: () => toggleRow(row, "reopen"),
    });
  }

  const statusLabel = (s: StatusFilter) => t(`observations.status_${s}`);
  const emptyText = $derived(status === "open" && filter === null ? t("observations.empty") : status === "resolved" && filter === null ? t("observations.empty_resolved") : status === "new" && filter === null ? t("observations.empty_new") : t("observations.filter_empty"));
</script>

<div class="list-screen">
  <div class="topbar">
    <button class="plain back" onclick={() => back()}>← {t("nav.back")}</button>
    <strong class="grow title">{t("observations.title")}</strong>
    {#if loaded}<span class="muted">{shown.length === 1 ? t("observations.count_one") : t("observations.count", { count: shown.length })}</span>{/if}
  </div>
  <ErrorBanner {error} ondismiss={() => (error = null)} />

  {#if loaded && rows.length > 0}
    <div class="chips status" role="group" aria-label={t("observations.status")}>
      {#each ["open", "resolved", "new"] as const as s (s)}
        {#if s !== "new" || currentVisitId !== null}
          <button type="button" class="chip" class:on={status === s} aria-pressed={status === s} onclick={() => (status = s)}>{statusLabel(s)} ({counts[s]})</button>
        {/if}
      {/each}
    </div>
  {/if}
  {#if chips.length > 0}
    <div class="chips" role="group" aria-label={t("observations.fractions")}>
      <button type="button" class="chip" class:on={filter === null} aria-pressed={filter === null} onclick={() => (filter = null)}>{t("observations.all")}</button>
      {#each chips as code (code)}
        <button type="button" class="chip" class:on={filter === code} aria-pressed={filter === code} onclick={() => (filter = code)}>{code === "" ? t("observations.no_fraction") : code}</button>
      {/each}
    </div>
  {/if}

  <div class="scroller" bind:this={scroller}>
    {#if !loaded}
      <p class="muted pad">{t("common.loading")}</p>
    {:else if rows.length === 0}
      <p class="muted pad">{t("observations.empty")}</p>
    {:else if shown.length === 0}
      <p class="muted pad">{emptyText}</p>
    {:else}
      <ul class="rows">
        {#each shown as row (row.id)}
          {@const action = rowAction(row, openVisitId)}
          <li class:done={row.resolvedAt !== null}>
            <button type="button" class="row" onclick={() => open(row)}>
              <span class="thumb">
                {#if row.thumbPath}
                  <img src={convertFileSrc(row.thumbPath)} alt="" loading="lazy" decoding="async" draggable="false" onload={(e) => sized(row.id, e)} />
                  {#if row.thumbAnnotation && sizes[row.id]}
                    <ShapesOverlay shapes={row.thumbAnnotation.shapes} width={sizes[row.id].w} height={sizes[row.id].h} fit="cover" thumb />
                  {/if}
                {:else if row.photoId === null}
                  <span class="nophoto">{t("observations.no_photo")}</span>
                {/if}
              </span>
              <span class="text">
                <span class="head"><strong class="ref">{row.ref}</strong>{#if row.provisional}<span class="prov" title={t("ref.provisional_hint")}>{t("ref.provisional")}</span>{/if}{#if row.fraction}<span class="frac">{row.fraction}</span>{/if}{#if row.resolvedAt !== null}<span class="resolved">{t("observations.resolved")}</span>{/if}</span>
                <span class="plan">{row.planTitle}{#if row.resolvedAt !== null && row.resolvedVisitNumber !== null}{" · "}{t("observations.resolved_in", { number: row.resolvedVisitNumber })}{:else}{@const from = reopenedFrom(row)}{#if from !== null}{" · "}{t("observations.reopened_from", { number: from })}{/if}{/if}</span>
                <span class="desc">{descriptionStart(row.description)}</span>
              </span>
            </button>
            <button type="button" class="icon act" disabled={busyId !== null} onclick={() => rowTapped(row, action)} aria-label={`${action === "resolve" ? t("observations.resolve") : t("observations.reopen")} ${row.ref}`} title={action === "resolve" ? t("observations.resolve") : t("observations.reopen")}><Icon name={action === "resolve" ? "check" : "undo"} /></button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  <VisitGate bind:this={visitGate} projectId={route.projectId} onerror={(e) => (error = e)} onchanged={() => void refreshVisit()} />
  <ReopenAsk bind:this={reopenAsk} />
</div>

<style>
  .list-screen { position: absolute; inset: 0; display: flex; flex-direction: column; }
  .topbar { display: flex; align-items: center; gap: 0.5rem; padding: 0.25rem 12px; background: #fff; border-bottom: 1px solid #ddd; }
  .title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .topbar .back { justify-content: center; }
  .list-screen > :global(.banner) { margin: 0.4rem 12px; }
  .chips { display: flex; gap: 0.5rem; padding: 0.5rem 12px; overflow-x: auto; background: #fff; border-bottom: 1px solid #ddd; flex: none; }
  .chip { flex: none; border-radius: 22px; }
  /* The three statuses wrap instead of scrolling sideways: none may be cut off at 360 px or with a large font. */
  .chips.status { flex-wrap: wrap; overflow-x: visible; }
  .chips.status .chip { flex: 0 1 auto; max-width: 100%; }
  .chip.on { background: #143c78; color: #fff; border-color: #143c78; }
  .scroller { flex: 1; min-height: 0; overflow-y: auto; padding-bottom: env(safe-area-inset-bottom); }
  .pad { padding: 0 16px; }
  .rows { list-style: none; margin: 0; padding: 0; }
  .rows li { display: flex; align-items: center; border-bottom: 1px solid #e3e3e3; background: #fff; }
  .rows li.done { background: #f7faf7; }
  .act { margin-right: 8px; }
  /* Fixed height: the restored scroll position must land on the same rows whatever has loaded. */
  .row { display: flex; align-items: center; gap: 0.75rem; flex: 1; min-width: 0; height: 76px; padding: 0 12px; border: none; border-radius: 0; background: none; text-align: left; }
  .row:active { background: #e6e6e6; }
  .thumb { position: relative; flex: none; width: 56px; height: 56px; border-radius: 6px; overflow: hidden; background: #e8e8e8; border: 1px solid #ccc; }
  .thumb img { display: block; width: 100%; height: 100%; object-fit: cover; }
  .nophoto { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; font-size: 10px; color: #777; text-align: center; padding: 2px; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; font-size: 14px; line-height: 1.25; }
  .head { display: flex; align-items: center; gap: 0.4rem; min-width: 0; }
  .ref { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .head .prov { flex: none; margin-left: 0; }
  .resolved { flex: none; font-size: 11px; padding: 0 7px; border-radius: 10px; background: #e3f1e4; color: #1b5e20; }
  .frac { flex: none; font-size: 11px; padding: 0 7px; border-radius: 10px; background: #e3ebf7; color: #143c78; }
  .plan { color: #666; font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .desc { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
