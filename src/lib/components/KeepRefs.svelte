<script lang="ts">
  // A text whose refs never break at a hyphen ("LAM-A-" / "02" at 360 px): each ref it names is in a
  // `white-space: nowrap` span (nobreak.ts, review of PR 12 item 7).
  import { keepTogether } from "../nobreak";
  let { text, refs }: { text: string; refs: readonly (string | null)[] } = $props();
</script>

{#each keepTogether(text, refs) as piece, i (i)}{#if piece.keep}<span class="nb">{piece.text}</span>{:else}{piece.text}{/if}{/each}
