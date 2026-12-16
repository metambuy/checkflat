<script lang="ts">
  // Start a visit (date and optional attendees), or edit one (D-032). With `replacing`, the visit
  // that is still open is ended when this one starts — in that order, so Cancel changes nothing.
  import { onMount, untrack } from "svelte";
  import { api, asAppError, type AppError, type Visit } from "../api";
  import { errorText } from "../errors";
  import { t } from "../i18n.svelte";
  import ErrorBanner from "../components/ErrorBanner.svelte";

  let {
    projectId,
    today,
    visit = null,
    replacing = null,
    intro = null,
    onsaved,
    onclose,
  }: {
    projectId: string;
    /** The device's local day, `yyyy-mm-dd`: the date a new visit proposes. */
    today: string;
    /** Edit mode: the visit being edited (its number is in the title). */
    visit?: Visit | null;
    /** The open visit this one replaces (the gate's "end it and start new"). */
    replacing?: Visit | null;
    /** A line above the form, e.g. why a visit is needed. */
    intro?: string | null;
    onsaved: (v: Visit) => void;
    onclose: () => void;
  } = $props();

  // Seeded once, from the visit being edited or today.
  let date = $state(untrack(() => visit?.date ?? today));
  let attendees = $state(untrack(() => visit?.attendees ?? ""));
  let saving = $state(false);
  let error = $state<AppError | null>(null);
  let box = $state<HTMLDivElement | null>(null);
  onMount(() => box?.focus());

  const valid = $derived(/^\d{4}-\d{2}-\d{2}$/.test(date));

  async function save() {
    if (!valid || saving) return;
    saving = true;
    error = null;
    try {
      if (visit) {
        onsaved(await api.updateVisit(visit.id, date, attendees));
      } else {
        if (replacing) await api.closeVisit(replacing.id);
        onsaved(await api.startVisit(projectId, date, attendees));
      }
    } catch (e) {
      error = asAppError(e);
      saving = false;
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => { if (e.target === e.currentTarget && !saving) onclose(); }}>
  <div bind:this={box} class="dialog" role="dialog" aria-modal="true" aria-labelledby="visit-dialog-title" tabindex="-1" onkeydown={(e) => { if (e.key === "Escape" && !saving) { e.preventDefault(); onclose(); } }}>
    <h2 id="visit-dialog-title">{visit ? t("visit.edit_title", { number: visit.number }) : t("visit.start_title")}</h2>
    {#if intro}<p class="muted">{intro}</p>{/if}
    {#if replacing}<p class="muted">{t("visit.start_replacing", { number: replacing.number })}</p>{/if}
    <ErrorBanner {error} ondismiss={() => (error = null)} />
    <form onsubmit={(e) => { e.preventDefault(); void save(); }}>
      <label class="field">
        <span>{t("visit.date")}</span>
        <input type="date" bind:value={date} required disabled={saving} />
      </label>
      <label class="field">
        <span>{t("visit.attendees")}</span>
        <input bind:value={attendees} maxlength={500} placeholder={t("visit.attendees_placeholder")} autocomplete="off" disabled={saving} />
      </label>
      <div class="actions">
        <button type="button" onclick={onclose} disabled={saving}>{t("common.cancel")}</button>
        <button type="submit" class="primary" disabled={!valid || saving}>{visit ? t("common.save") : t("visit.begin")}</button>
      </div>
    </form>
  </div>
</div>

<style>
  h2 { margin-top: 0; }
  .field { display: flex; flex-direction: column; gap: 0.2rem; margin-top: 0.5rem; }
  .field input { width: 100%; box-sizing: border-box; }
</style>
