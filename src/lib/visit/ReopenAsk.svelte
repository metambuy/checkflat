<script lang="ts">
  // The question before an observation resolved in an earlier visit is reopened (D-033):
  // `ask(...)` resolves true on Confirm and false on Cancel, Escape or Back (`cancel()`).
  import { t } from "../i18n.svelte";
  import ConfirmDialog from "../components/ConfirmDialog.svelte";
  import { longDate } from "./gate";

  let pending = $state<{ message: string; ref: string; resolve: (ok: boolean) => void } | null>(null);

  /** "Reopen LAM-A-01? It was resolved in Visit 2 (10.12.2026). It becomes open again, with the same number." */
  export function ask(o: { ref: string; visitNumber: number | null; visitDate: string | null }): Promise<boolean> {
    pending?.resolve(false);
    const message =
      o.visitNumber !== null && o.visitDate !== null
        ? t("observations.reopen_confirm", { ref: o.ref, number: o.visitNumber, date: longDate(o.visitDate) })
        : t("observations.reopen_confirm_plain", { ref: o.ref });
    return new Promise((resolve) => (pending = { message, ref: o.ref, resolve }));
  }
  export function isOpen(): boolean {
    return pending !== null;
  }
  export function cancel() {
    finish(false);
  }
  function finish(ok: boolean) {
    const p = pending;
    pending = null;
    p?.resolve(ok);
  }
</script>

<ConfirmDialog open={pending !== null} message={pending?.message ?? ""} keep={pending ? [pending.ref] : []} confirmLabel={t("observations.reopen")} onconfirm={() => finish(true)} oncancel={() => finish(false)} />
