<script lang="ts">
  // Over the stream without Big Picture: a game that is not running yet (starting, updating, late or failed), or a Steam
  // window that waits for an answer.
  import type { PlayInfo, SteamNeeds } from '../../state/api';
  import { notice, steamNeeds } from './launch';

  /** During a game the alert leaves by itself; the menu keeps it. */
  const IN_GAME_MS = 15_000;

  let {
    info,
    locked = false,
    pad = false,
    onview,
    onstop,
  }: {
    info: PlayInfo | null;
    /** The stream has the mouse: say how to get it back before asking for a click. */
    locked?: boolean;
    /** A controller is connected: say how it reaches these buttons. It goes on playing, so it does not press them here. */
    pad?: boolean;
    onview: (show: 'steam' | 'game') => void;
    /** Stop the stream and go to the Library. */
    onstop: () => void;
  } = $props();
  let hidden = $state<SteamNeeds | null>(null);
  const needs = $derived(steamNeeds(info));
  const running = $derived(info?.game?.phase === 'running');
  const n = $derived(notice(info, hidden));
  $effect(() => {
    if (!needs) return void (hidden = null); // answered: the same question may come again
    if (!running) return;
    const t = setTimeout(() => (hidden = needs), IN_GAME_MS);
    return () => clearTimeout(t);
  });
</script>

<!-- Always rendered, so a screen reader hears each change. Under the ghost bar: Steam's dialogs open in the middle, toasts and the sound button are at the bottom. -->
<div class="at" role="status" aria-live="polite">
  {#if n?.tone === 'wait'}
    <div class="glass pill"><span class="spin"></span><span>{n.title}{#if n.detail}<small class="muted">{n.detail}</small>{/if}</span></div>
  {:else if n}
    <div class="glass card">
      <h3>{n.title}</h3>
      <p class="muted">{n.detail}</p>
      {#if locked}<p class="muted">Hold Esc to get your mouse back.</p>{/if}
      {#if pad}<p class="muted">With a controller: Back + Start, then Menu.</p>{/if}
      <div class="row">
        {#if info?.steamShown}<button class="btn" onclick={() => onview('game')}>Back to game</button>
        {:else}<button class="btn" onclick={() => onview('steam')}>Show Steam</button>{/if}
        {#if n.needs}<button class="btn ghost" onclick={() => (hidden = needs)}>Hide</button>
        {:else}<button class="btn ghost" onclick={onstop}>Stop stream</button>{/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .at { position: absolute; left: 50%; top: 76px; transform: translateX(-50%); z-index: 34; }
  .pill { display: flex; gap: 12px; align-items: center; padding: 10px 18px; border-radius: 999px; font-weight: 500; }
  .pill small { display: block; font-size: 12px; font-weight: 400; }
  .card { padding: 18px 20px; width: min(420px, calc(100vw - 32px)); display: grid; gap: 8px; border-radius: var(--r-card); }
  .card:hover { transform: none !important; rotate: none !important; } /* no lift over the video, whatever the style does to cards */
  .card p { margin: 0; }
  .row { display: flex; gap: 10px; margin-top: 6px; flex-wrap: wrap; }
  .spin { flex: none; width: 14px; height: 14px; border-radius: 50%; border: 2px solid color-mix(in srgb, #fff 25%, transparent); border-top-color: var(--accent); animation: sp .8s linear infinite; }
  @keyframes sp { to { transform: rotate(360deg); } }
</style>
