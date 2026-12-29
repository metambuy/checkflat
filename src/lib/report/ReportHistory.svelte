<script lang="ts">
  // The report history of a project (D-030): every report until the user deletes it — date,
  // fractions, language, pages, size — with Open and Share on Android, Open and "Save a copy…" on
  // desktop (Sprint 6b, D-029), and Delete after a confirmation. The card owns its own buttons: each
  // row's actions are inside the row, the row inside the card. A report made on another device came
  // with an imported project without its PDF (D-035): its row says so and has only Delete.
  import { onMount } from "svelte";
  import { api, asAppError, type AppError, type ReportInfo } from "../api";
  import { lang, t } from "../i18n.svelte";
  import { isAndroid } from "../platform";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { formatDateTime, formatSize, fractionsLabel } from "./format";

  let {
    projectId,
    reports,
    loaded,
    busy,
    onchanged,
    onerror,
  }: {
    projectId: string;
    reports: ReportInfo[];
    loaded: boolean;
    /** A run is in progress: Open, Share and Save wait for it, as they always have. */
    busy: boolean;
    /** The list changed on disk (a report is gone): read it again. */
    onchanged: () => void;
    onerror: (e: AppError) => void;
  } = $props();

  /** Open/Share/Save in flight: the copy for the other app (or the save dialog) is open. */
  let handing = $state(false);
  /** Null until known: the buttons differ (Share on Android, Save a copy on desktop). */
  let android = $state<boolean | null>(null);
  /** The file name of the last "Save a copy…", until something else happens. */
  let savedName = $state<string | null>(null);
  let toDelete = $state<ReportInfo | null>(null);
  onMount(() => void isAndroid().then((a) => (android = a)));

  async function hand(report: ReportInfo, action: "open" | "share" | "save") {
    handing = true;
    savedName = null;
    try {
      if (action === "open") await api.openReport(projectId, report.id);
      else if (action === "share") await api.shareReport(projectId, report.id, t("report.share_title"));
      else savedName = (await api.saveReportCopy(projectId, report.id, t("report.save_title"))) ?? null;
    } catch (e) {
      const err = asAppError(e);
      if (err.code === "no_report") onchanged();
      onerror(err);
    } finally {
      handing = false;
    }
  }

  async function remove() {
    if (!toDelete) return;
    const report = toDelete;
    toDelete = null;
    savedName = null;
    try {
      await api.deleteReport(projectId, report.id);
    } catch (e) {
      onerror(asAppError(e));
    } finally {
      onchanged();
    }
  }

  const pagesLabel = (n: number) => (n === 1 ? t("report.pages_one") : t("report.pages", { count: n }));
  const describe = (r: ReportInfo) =>
    t(r.visit ? "report.item_visit" : "report.item", {
      visit: r.visit ? t("report.visit", { number: r.visit.number }) : "",
      date: formatDateTime(new Date(r.createdAt)),
      fractions: fractionsLabel(r.fractions, t("report.fractions_all"), t("report.no_fraction")),
      lang: t(r.lang === "pt" ? "lang.pt" : "lang.en"),
      pages: pagesLabel(r.pages),
      size: formatSize(r.bytes, lang()),
    });
</script>

<section class="card" aria-labelledby="history-heading">
  <h2 id="history-heading">{t("report.history")}</h2>
  {#if reports.length === 0}
    {#if loaded}<p class="muted none">{t("report.none")}</p>{/if}
  {:else}
    <ul class="list">
      {#each reports as r (r.id)}
        <li class="item">
          <p class="meta">{describe(r)}</p>
          {#if android !== null}
            <div class="row acts">
              {#if r.pdfElsewhere}
                <span class="muted grow">{t("report.pdf_elsewhere")}</span>
              {:else}
                <button onclick={() => hand(r, "open")} disabled={busy || handing}>{t("report.open")}</button>
                {#if android}
                  <button onclick={() => hand(r, "share")} disabled={busy || handing}>{t("report.share")}</button>
                {:else}
                  <button onclick={() => hand(r, "save")} disabled={busy || handing}>{t("report.save_copy")}</button>
                {/if}
              {/if}
              <button class="danger" onclick={() => (toDelete = r)} disabled={handing} aria-label={t("report.delete_label", { name: r.name })}>{t("common.delete")}</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if savedName}<p class="muted saved">{t("report.saved", { name: savedName })}</p>{/if}
</section>

<ConfirmDialog
  open={toDelete !== null}
  message={t(toDelete?.pdfElsewhere ? "report.delete_elsewhere_confirm" : "report.delete_confirm")}
  confirmLabel={t("common.delete")}
  danger
  onconfirm={remove}
  oncancel={() => (toDelete = null)}
/>

<style>
  h2 { margin-top: 0; }
  .none { margin: 0; }
  .item { padding: 0.5rem 0; border-top: 1px solid #e3e3e3; }
  .item:first-child { border-top: none; padding-top: 0; }
  .meta { margin: 0 0 0.4rem; overflow-wrap: anywhere; }
  .saved { overflow-wrap: anywhere; }
</style>
