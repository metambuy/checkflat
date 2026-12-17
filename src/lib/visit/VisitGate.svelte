<script lang="ts">
  // The visit gate (D-032, Martín's addition): `run(action)` performs the action ("+" or Resolve)
  // only once there is a visit to put it in. No open visit: the start dialog first. An open visit
  // dated another day: "Continue Visit N (dd.mm) or end it and start a new one?". The decision
  // itself is the pure `gate()` (gate.ts); this component is its dialogs.
  import { api, asAppError, type AppError, type Visit } from "../api";
  import { t } from "../i18n.svelte";
  import { continuedVisits, gate, localToday, shortDate } from "./gate";
  import VisitStartDialog from "./VisitStartDialog.svelte";

  let { projectId, onerror, onchanged = () => {} }: { projectId: string; onerror: (e: AppError) => void; onchanged?: () => void } = $props();

  type Pending =
    | { kind: "start"; replacing: Visit | null; action: () => unknown }
    | { kind: "ask"; open: Visit; action: () => unknown };
  let pending = $state<Pending | null>(null);
  let box = $state<HTMLDivElement | null>(null);
  $effect(() => {
    if (pending?.kind === "ask") box?.focus();
  });

  /** Reads the open visit afresh each time: it may have been ended or started on another screen. */
  export async function run(action: () => unknown): Promise<void> {
    let open: Visit | null;
    try {
      const status = await api.getVisitStatus(projectId);
      open = status.visit && status.visit.closedAt === null ? status.visit : null;
    } catch (e) {
      onerror(asAppError(e));
      return;
    }
    switch (gate(open, localToday(), continuedVisits)) {
      case "ok": await action(); break;
      case "start": pending = { kind: "start", replacing: null, action }; break;
      case "ask": pending = { kind: "ask", open: open!, action }; break;
    }
  }

  async function proceed(p: Pending) {
    pending = null;
    await p.action();
  }
</script>

{#if pending?.kind === "ask"}
  {@const p = pending}
  <div class="backdrop" role="presentation" onclick={(e) => { if (e.target === e.currentTarget) pending = null; }}>
    <div bind:this={box} class="dialog" role="dialog" aria-modal="true" tabindex="-1" onkeydown={(e) => { if (e.key === "Escape") { e.preventDefault(); pending = null; } }}>
      <p>{t("visit.gate_ask", { number: p.open.number, date: shortDate(p.open.date) })}</p>
      <div class="stack">
        <button class="primary" onclick={() => { continuedVisits.add(p.open.id); void proceed(p); }}>{t("visit.gate_continue", { number: p.open.number })}</button>
        <button onclick={() => (pending = { kind: "start", replacing: p.open, action: p.action })}>{t("visit.gate_new")}</button>
        <button onclick={() => (pending = null)}>{t("common.cancel")}</button>
      </div>
    </div>
  </div>
{:else if pending?.kind === "start"}
  {@const p = pending}
  <VisitStartDialog
    {projectId}
    today={localToday()}
    replacing={p.replacing}
    intro={p.replacing ? null : t("visit.start_first")}
    onsaved={() => { onchanged(); void proceed(p); }}
    onclose={() => (pending = null)}
  />
{/if}

<style>
  .dialog p { margin-top: 0; }
  /* Three buttons stacked: side by side they would not fit at 360 px. */
  .stack { display: flex; flex-direction: column; gap: 0.5rem; margin-top: 1rem; }
  .stack button { width: 100%; }
</style>
