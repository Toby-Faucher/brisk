<script lang="ts" module>
  import type { Game } from '../../state/api';
  /** Stable per-game hue for the placeholder and the hero wash. */
  export const hue = (g: Game) => (g.appid * 47) % 360;
  // Covers that have loaded once show at once when their card mounts again (a shelf scrolled back, another shelf).
  const seen = new Set<string>();
</script>

<script lang="ts">
  import { artSrc } from '../../state/art';
  import type { Snippet } from 'svelte';
  import { systemName, systemOf } from './library';

  let { game, style = '', children }: { game: Game; style?: string; children?: Snippet } = $props();
  // set by onerror; a different cover in the same slot gets another try
  let failed = $derived.by(() => (void game.cover, false));
  let loaded = $derived(seen.has(game.cover));
  const h = $derived(hue(game));
  // No art to show: the title on a dark card, with what runs it as the badge.
  const badge = $derived(game.via && !game.emulator ? game.via : systemName(systemOf(game)));
</script>

<!-- decorative: the name is next to it, and a card says the rest in its own text -->
<div class="cover" aria-hidden="true" class:pic={game.cover && !failed} class:wait={game.cover && !failed && !loaded} style="background:{game.cover && !failed ? 'var(--panel2)' : `linear-gradient(160deg,hsl(${h} 45% 26%),#12151c)`};{style}">
  {#if game.cover && !failed}
    <img {@attach artSrc(game.cover)} alt="" class:in={loaded} loading="lazy" decoding="async" onload={() => (seen.add(game.cover), (loaded = true))} onerror={() => (failed = true)} />
  {:else}
    <span class="title"><i class="sys">{badge}</i><b class="game">{game.name}</b></span>
    <b class="letter">{game.name.trim().charAt(0).toUpperCase() || '?'}</b>
  {/if}
  {@render children?.()}
</div>

<style>
  .cover { border-radius: 16px; position: relative; overflow: hidden; display: grid; place-items: center; color: #fff; aspect-ratio: 2 / 3; container-type: inline-size; }
  .cover::before { content: ''; position: absolute; inset: 0; background: radial-gradient(90% 70% at 20% 10%, rgba(255, 255, 255, .28), transparent 60%); }
  /* art on its way: a quiet panel, then the picture fades in over it */
  .cover.pic::before { display: none; }
  img { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover; opacity: 0; transition: opacity .25s var(--ease); }
  img.in { opacity: 1; }
  b { font-weight: 700; text-shadow: 0 6px 24px rgba(0, 0, 0, .35); }
  /* a cover in a list is too small for a title: its first letter */
  .letter { display: none; font-size: 16px; }
  .title { position: absolute; inset: 0; display: flex; flex-direction: column; justify-content: center; gap: 8px; padding: 10%; } /* centred: a card's chips are above it, its Details button below */
  .game { font-size: 15px; line-height: 1.2; letter-spacing: -.01em; text-align: left; overflow-wrap: anywhere; display: -webkit-box; -webkit-line-clamp: 4; line-clamp: 4; -webkit-box-orient: vertical; overflow: hidden; }
  .sys { align-self: flex-start; font-style: normal; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 999px; background: #0008; color: #fff; }
  @container (max-width: 80px) {
    .title { display: none; }
    .letter { display: block; }
  }
</style>
