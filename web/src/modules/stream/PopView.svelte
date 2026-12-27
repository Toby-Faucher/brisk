<script lang="ts">
  // What the popped-out window shows: one DS screen as large as fits, turned as asked, and a small bar that comes out
  // at the top edge like the ghost bar. It is mounted in the other window's document, so it uses that window's timers.
  import { onMount } from 'svelte';
  import Icon from '../../ui/Icon.svelte';
  import type { Rect, Screen, Turn } from './ds';
  import { EDGE_PX, HIDE_MS, TOUCH_EDGE_PX } from './ghostbar';

  let {
    win,
    screen,
    turn,
    part,
    onswap,
    onturn,
    onback,
  }: {
    win: Window;
    screen: Screen;
    turn: Turn;
    /** The screen's place in the frame; null until the first frame. */
    part: Rect | null;
    onswap: () => void;
    onturn: () => void;
    onback: () => void;
  } = $props();

  const INTRO_MS = 3000; // the bar shows itself once, so it can be found
  let canvas: HTMLCanvasElement;
  let bar: HTMLElement;
  let visible = $state(true);
  let ctx: CanvasRenderingContext2D | null = null;
  let timer = 0;

  export const picture = () => canvas;
  export function draw(src: CanvasImageSource) {
    if (!part) return;
    const { x, y, w, h } = part;
    if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
    ctx ??= canvas.getContext('2d', { alpha: false, desynchronized: true });
    ctx?.drawImage(src, x, y, w, h, 0, 0, w, h);
  }

  const hideIn = (ms: number) => {
    win.clearTimeout(timer);
    timer = win.setTimeout(() => (visible = false), ms);
  };
  function move(e: PointerEvent) {
    const edge = e.pointerType === 'touch' ? TOUCH_EDGE_PX : EDGE_PX;
    if (e.clientY <= edge || bar.contains(e.target as Node)) {
      win.clearTimeout(timer);
      timer = 0;
      visible = true;
    } else if (visible && !timer) hideIn(HIDE_MS);
  }
  const full = () => {
    const d = win.document;
    void (d.fullscreenElement ? d.exitFullscreen() : d.documentElement.requestFullscreen()).catch(() => {});
  };

  onMount(() => {
    const focus = () => win.document.activeElement === win.document.body && canvas.focus();
    win.addEventListener('focus', focus);
    hideIn(INTRO_MS);
    return () => {
      win.removeEventListener('focus', focus);
      win.clearTimeout(timer);
    };
  });
  const label = $derived(screen === 'top' ? 'Top screen' : 'Bottom screen');
  const other = $derived(screen === 'top' ? 'bottom' : 'top');
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="view" onpointermove={move} onpointerdown={move}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <canvas
    bind:this={canvas}
    tabindex="0"
    aria-label={label}
    class:side={turn % 2 === 1}
    style:--ar={part ? part.w / part.h : 4 / 3}
    style:--turn="{turn * 90}deg"
  ></canvas>
  <!-- A click on a button leaves the keys with the game (mousedown would move the focus). -->
  <div class="bar glass" class:on={visible} role="toolbar" aria-label="DS screen" tabindex="-1" bind:this={bar}
    onmousedown={(e) => e.preventDefault()}
    onfocusin={() => (win.clearTimeout(timer), (timer = 0), (visible = true))}
    onfocusout={() => hideIn(HIDE_MS)}
  >
    <button class="ic" aria-label="Show the {other} screen here" onclick={onswap}><Icon name="swap" /><span class="tip">Show the {other} screen here</span></button>
    <button class="ic" aria-label="Turn" onclick={onturn}><Icon name="turn" /><span class="tip">Turn</span></button>
    <button class="ic" aria-label="Fullscreen" onclick={full}><Icon name="full" /><span class="tip">Fullscreen</span></button>
    <button class="ic" aria-label="Put it back" onclick={onback}><Icon name="popin" /><span class="tip">Put it back</span></button>
  </div>
</div>

<style>
  .view { position: fixed; inset: 0; overflow: hidden; background: #000; container-type: size; }
  canvas { position: absolute; left: 50%; top: 50%; width: min(100cqw, 100cqh * var(--ar)); aspect-ratio: var(--ar); transform: translate(-50%, -50%) rotate(var(--turn)); outline: none; touch-action: none; display: block; }
  /* Turned a quarter: its width runs along the window's height. */
  canvas.side { width: min(100cqh, 100cqw * var(--ar)); }
  .bar { position: absolute; top: 8px; left: 50%; padding: 4px; display: flex; gap: 2px; border-radius: 999px; transform: translateX(-50%) translateY(-64px); transition: transform .3s var(--ease); }
  .bar.on { transform: translateX(-50%); }
  .ic { width: 32px; height: 32px; border-radius: 11px; display: grid; place-items: center; border: 0; background: transparent; color: var(--fg); cursor: pointer; position: relative; transition: background .18s; }
  .ic:hover { background: color-mix(in srgb, #fff 10%, transparent); }
  .tip { position: absolute; top: calc(100% + 8px); left: 50%; transform: translateX(-50%); background: #000c; color: #fff; font-size: 11.5px; padding: 3px 8px; border-radius: 7px; white-space: nowrap; opacity: 0; pointer-events: none; transition: opacity .18s var(--ease); }
  .ic:hover .tip, .ic:focus-visible .tip { opacity: 1; }
</style>
