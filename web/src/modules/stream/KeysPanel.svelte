<script lang="ts" module>
  import type { Attachment } from 'svelte/attachments';

  /**
   * A button that holds a key: down on pointer down, up on pointer up or cancel (mouse, touch, pen;
   * the pointer is captured, so sliding off does not leave it stuck). Enter or Space on the focused
   * button is a tap (down then up). Pointer down does not take focus, so a touch never opens the
   * page's own keyboard.
   */
  export function pressKey(down: () => void, up: () => void): Attachment<HTMLElement> {
    return (el) => {
      let on = false;
      const end = () => {
        if (!on) return;
        on = false;
        up();
      };
      const start = (e: PointerEvent) => {
        if (e.button !== 0 || on) return;
        e.preventDefault();
        try {
          el.setPointerCapture(e.pointerId);
        } catch {}
        on = true;
        down();
      };
      const click = (e: MouseEvent) => {
        if (e.detail !== 0 || on) return; // a pointer click was already sent by down/up
        down();
        up();
      };
      el.addEventListener('pointerdown', start);
      el.addEventListener('pointerup', end);
      el.addEventListener('pointercancel', end);
      el.addEventListener('lostpointercapture', end);
      el.addEventListener('click', click);
      return () => {
        end();
        el.removeEventListener('pointerdown', start);
        el.removeEventListener('pointerup', end);
        el.removeEventListener('pointercancel', end);
        el.removeEventListener('lostpointercapture', end);
        el.removeEventListener('click', click);
      };
    };
  }
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { COMMON, FULL, MOD_BITS, padActions, snap, step, stickyKeys, type Key, type PadSnap, type PadView, type Send } from './osk';

  let {
    send,
    onclose,
    onmenu,
    pads = () => (typeof navigator !== 'undefined' && navigator.getGamepads ? navigator.getGamepads() : []),
  }: {
    /** One key to the host (`KeyboardEvent.code`, down or up, modifier bits). */
    send: Send;
    onclose: () => void;
    /** Open the stream's menu instead; `pad`: with a controller. */
    onmenu?: (pad: boolean) => void;
    /** The pads to read for navigation (tests pass fakes). */
    pads?: () => readonly (PadView | null)[];
  } = $props();

  let more = $state(false);
  let panel: HTMLElement;
  // svelte-ignore state_referenced_locally
  const sticky = stickyKeys((c, d, m) => send(c, d, m));
  let held = $state(new Set<string>());
  const down = (c: string) => (sticky.down(c), (held = sticky.held()));
  const up = (c: string) => (sticky.up(c), (held = sticky.held()));

  // Controller: d-pad / left stick moves the focus, A holds the focused key, B closes.
  const buttons = () => Array.from(panel?.querySelectorAll<HTMLButtonElement>('button[data-row]') ?? []);
  const grid = () => {
    const rows: HTMLButtonElement[][] = [];
    for (const b of buttons()) (rows[Number(b.dataset.row)] ??= []).push(b);
    return rows.filter(Boolean);
  };
  let at: [number, number] = [0, 0];
  let padHeld: HTMLButtonElement | null = null;
  let byPad = false; // the click under way comes from a controller
  const focusAt = () => grid()[at[0]]?.[at[1]]?.focus();

  onMount(() => {
    focusAt();
    let prev: PadSnap = { a: false, b: false, dir: null };
    let raf = 0;
    const merged = (): PadSnap => {
      const all = (pads() ?? []).filter((p): p is PadView => !!p).map(snap);
      return { a: all.some((s) => s.a), b: all.some((s) => s.b), dir: all.find((s) => s.dir)?.dir ?? null };
    };
    prev = merged(); // the chord that opened the panel is still held: no edges from it
    const loop = () => {
      const cur = merged();
      for (const a of padActions(prev, cur)) {
        if (a.type === 'move') {
          const g = grid();
          const focused = g.findIndex((r) => r.includes(document.activeElement as HTMLButtonElement));
          if (focused >= 0) at = [focused, g[focused].indexOf(document.activeElement as HTMLButtonElement)];
          at = step(
            g.map((r) => r.length),
            at,
            a.dir,
          );
          focusAt();
        } else if (a.type === 'press') {
          const b = grid()[at[0]]?.[at[1]];
          if (b?.dataset.code) (padHeld = b), down(b.dataset.code);
          else (byPad = true), b?.click(), (byPad = false);
        } else if (a.type === 'release' && padHeld) {
          up(padHeld.dataset.code!);
          padHeld = null;
        } else if (a.type === 'close') onclose();
      }
      prev = cur;
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      if (padHeld) up(padHeld.dataset.code!);
      sticky.releaseAll(); // no modifier stays down on the host
    };
  });
</script>

{#snippet row(keys: Key[], r: number)}
  <div class="row">
    {#each keys as key (key.code)}
      <button
        class="key mono"
        data-row={r}
        data-code={key.code}
        style={key.w ? `flex-grow:${key.w}` : ''}
        aria-pressed={key.code in MOD_BITS ? held.has(key.code) : undefined}
        aria-label={key.label === key.code ? key.label : `${key.label} (${key.code})`}
        {@attach pressKey(
          () => down(key.code),
          () => up(key.code),
        )}>{key.label}</button
      >
    {/each}
  </div>
{/snippet}

<div class="keys" role="dialog" aria-label="On-screen keys" bind:this={panel}>
  {#each COMMON as keys, r (r)}{@render row(keys, r)}{/each}
  {#if more}
    {#each FULL as keys, r (r)}{@render row(keys, COMMON.length + r)}{/each}
  {/if}
  <div class="row foot">
    <button class="chip" data-row={COMMON.length + (more ? FULL.length : 0)} aria-expanded={more} onclick={() => (more = !more)}>{more ? 'Fewer keys' : 'All keys'}</button>
    {#if onmenu}<button class="chip" data-row={COMMON.length + (more ? FULL.length : 0)} onclick={() => onmenu(byPad)}>Menu</button>{/if}
    <button class="chip" data-row={COMMON.length + (more ? FULL.length : 0)} onclick={onclose}>Close</button>
  </div>
  <p class="hint muted">Keys go to the game. Hold Esc to release the mouse. On a controller: Back + Start opens these keys, A presses, B closes. Menu has the games, the volume and the way out.</p>
</div>

<style>
  .keys { display: grid; gap: 6px; width: min(640px, calc(100vw - 32px)); }
  .row { display: flex; gap: 5px; }
  .key { flex: 1 1 0; min-width: 0; min-height: 38px; padding: 0 4px; border-radius: 9px; border: 0; cursor: pointer; font-size: 12.5px; background: color-mix(in srgb, #fff 9%, transparent); color: var(--fg); touch-action: manipulation; user-select: none; -webkit-user-select: none; transition: background .12s; }
  .key:hover { background: color-mix(in srgb, #fff 15%, transparent); }
  .key:active, .key[aria-pressed='true'] { background: color-mix(in srgb, var(--accent) 34%, transparent); }
  .key:focus-visible, .chip:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .foot { justify-content: space-between; margin-top: 2px; }
  .chip { display: inline-flex; padding: 5px 11px; border-radius: 999px; background: color-mix(in srgb, #fff 8%, transparent); font-size: 12.5px; border: 0; cursor: pointer; touch-action: manipulation; }
  .chip[aria-expanded='true'] { background: color-mix(in srgb, var(--accent) 24%, transparent); }
  .hint { margin: 0; font-size: 12px; }
</style>
