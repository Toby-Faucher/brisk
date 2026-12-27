<script lang="ts">
  // "Brisk was updated": a toast that stays until it is reloaded or dismissed. It never reloads by itself.
  import { onMount } from 'svelte';
  import { pollVisible } from '../state/host';
  import { update } from '../state/update';

  /** `held`: a stream is running, so say nothing yet. The other two are for tests. */
  let { held = false, check = update, reload = () => location.reload() }: { held?: boolean; check?: typeof update; reload?: () => void } = $props();
  const newer = $derived(check.newer);

  onMount(() => pollVisible(() => void check.check(), document, 60_000));

  // A keyboard or a controller that dismisses it goes back to where it came from.
  let from: HTMLElement | null = null;
  function focusin(e: FocusEvent) {
    const box = e.currentTarget as HTMLElement;
    if (!box.contains(e.relatedTarget as Node | null)) from = e.relatedTarget as HTMLElement | null;
  }
  function dismiss() {
    const inside = document.activeElement?.closest('.update');
    check.dismiss();
    if (inside && from?.isConnected) from.focus();
  }
  function keydown(e: KeyboardEvent) {
    if (e.key !== 'Escape') return; // B on a controller is Escape too
    e.preventDefault();
    dismiss();
  }
</script>

{#if $newer && !held}
  <div class="toast glass update" role="group" aria-label="Update" onfocusin={focusin}>
    <span>Brisk was updated</span>
    <button class="btn ghost" onclick={reload} onkeydown={keydown}>Reload</button>
    <button class="btn ghost x" aria-label="Dismiss" onclick={dismiss} onkeydown={keydown}><span aria-hidden="true">×</span></button>
  </div>
{/if}

<style>
  /* Toasts.svelte's .toast, which is scoped there. max-content: a grid item in the toast column, which is only half as wide
     as a phone's screen. */
  .update { padding: 7px 8px 7px 16px; border-radius: 14px; font-weight: 500; display: flex; gap: 8px; align-items: center; pointer-events: auto; width: max-content; max-width: calc(100vw - 24px); }
  span { margin-right: 4px; }
  .btn { padding: 4px 12px; font-size: 13px; min-height: 32px; }
  .x { width: 32px; padding: 0; justify-content: center; font-size: 17px; line-height: 1; }
  .x span { margin: 0; }
  /* The original look has no phone layout: its sidebar, with the machine pill at the foot, takes half of a narrow screen. */
  @media (max-width: 700px) { :global(:root[data-ui='brisk'] .toasts:has(.update)) { bottom: 72px; } }
</style>
