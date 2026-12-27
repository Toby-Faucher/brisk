<script lang="ts">
  import type { Game } from '../../state/api';
  import { gameKey } from '../../state/gameId';
  import GameCard from './GameCard.svelte';
  import Icon from '../../ui/Icon.svelte';
  import { cardsIn } from '../../ui/motion';
  import { tick } from 'svelte';
  import { visibleRange, wheelToX } from './library';
  import type { ShelfPlace } from './place';

  /** `pop`: the Library's last "cards in" moment (games arrived, a filter chip, a tag chip or the sort changed).
   *  `place`: where this shelf starts; it is kept up to date, so the Library can bring the shelf back as it was. */
  let { title, games, onpick, showFortnight = false, pop = { n: 0, at: 0 }, place }: { showFortnight?: boolean; title: string; games: Game[]; onpick: (g: Game) => void; pop?: { n: number; at: number }; place?: ShelfPlace } = $props();

  const CARD = 138;
  const GAP = 14;
  const PAGE = 60;
  // svelte-ignore state_referenced_locally
  const start = place; // only read at mount
  let left = $state(start?.left ?? 0);
  let width = $state(1200);
  let grid = $state(start?.grid ?? false);
  let shown = $state(start?.shown ?? PAGE);
  let row: HTMLElement | undefined = $state();
  const r = $derived(visibleRange(left, width, CARD + GAP, games.length));
  const full = $derived(games.length * (CARD + GAP) - GAP);
  const atStart = $derived(left <= 0);
  const atEnd = $derived(left + width >= full - 1);

  $effect(() => void (place && Object.assign(place, { left, grid, shown })));

  // The Shell remounts on navigation, so the observer and listener go with the node.
  const track = (node: HTMLElement) => {
    const ro = new ResizeObserver(() => (width = node.clientWidth));
    const onScroll = () => (left = node.scrollLeft);
    // a vertical wheel over the shelf moves it sideways until it hits an edge, then the page scrolls as usual
    const onWheel = (e: WheelEvent) => {
      const dx = wheelToX(e.deltaX, e.deltaY, node.scrollLeft, node.clientWidth, node.scrollWidth);
      if (dx == null) return;
      e.preventDefault();
      node.scrollLeft += dx;
    };
    ro.observe(node);
    node.addEventListener('scroll', onScroll, { passive: true });
    node.addEventListener('wheel', onWheel, { passive: false });
    row = node;
    node.scrollLeft = left; // back where it was
    return () => {
      ro.disconnect();
      node.removeEventListener('scroll', onScroll);
      node.removeEventListener('wheel', onWheel);
      row = undefined;
    };
  };
  // The cards on screen pop in at each new `pop`, and at mount only when it is that fresh (a shelf a filter brought
  // back); a shelf the search brings back, a data refresh and the cards scrolling mounts stay still. Cards the filter
  // view transition has named are left to it (an opacity 0 would be in its snapshot).
  let section: HTMLElement | undefined = $state();
  $effect(() => {
    const p = pop;
    if (!p.n || performance.now() - p.at > 300) return;
    let off = () => {};
    let stop = false; // a newer pop or an unmount before tick(): never start a tween nobody can cancel
    void tick().then(() => {
      if (stop) return;
      const els = [...(section?.querySelectorAll<HTMLElement>('.slot, .grid > [data-gid]') ?? [])].filter((e) => {
        const r = e.getBoundingClientRect();
        return !e.style.viewTransitionName && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
      });
      off = cardsIn(els.slice(0, 24));
    });
    return () => ((stop = true), off());
  });
  const page = (dir: number) => row?.scrollBy({ left: dir * Math.max(CARD + GAP, row.clientWidth - 2 * (CARD + GAP)), behavior: 'smooth' });
  const focusCard = (gid: string) => section?.querySelector<HTMLElement>(`[data-gid="${CSS.escape(gid)}"] .g`)?.focus();
  // A controller's Y toggles with the focus on a card (or on "Show more"), which this takes off the page: the focus
  // goes back to the same game, or to the first one.
  const toggle = async () => {
    const at = section?.contains(document.activeElement) ? (document.activeElement as HTMLElement) : null;
    const gid = at?.closest<HTMLElement>('[data-gid]')?.dataset.gid;
    const i = Math.max(0, games.findIndex((g) => gameKey(g) === gid));
    grid = !grid;
    shown = PAGE * Math.ceil((i + 1) / PAGE);
    left = grid || (i + 1) * (CARD + GAP) <= width ? 0 : Math.min(i * (CARD + GAP), full - width);
    if (!at || at.closest('h4')) return;
    await tick();
    focusCard(gid ?? gameKey(games[0]));
  };
  // With a controller the focus goes on to the first of the new games, not down with the button.
  const showMore = async (e: MouseEvent) => {
    const pad = 'pad' in document.documentElement.dataset && document.activeElement === e.currentTarget;
    const next = games[shown];
    shown += PAGE;
    if (!pad || !next) return;
    await tick();
    focusCard(gameKey(next));
  };
</script>

<section class="shelf" data-shelf={title} bind:this={section}>
  <h4 class="reveal">
    <span>{title} <span class="n">{games.length}</span></span>
    <span class="acts">
      {#if !grid && !(atStart && atEnd)}
        <button class="chev" aria-label="Scroll {title} left" aria-disabled={atStart} onclick={() => page(-1)}><Icon name="chev" size={16} /></button>
        <button class="chev r" aria-label="Scroll {title} right" aria-disabled={atEnd} onclick={() => page(1)}><Icon name="chev" size={16} /></button>
      {/if}
      {#if games.length > 6}<button class="more" aria-expanded={grid} onclick={toggle}><span class="key" aria-hidden="true">Y</span>{grid ? 'Show less' : 'Show all'}</button>{/if}
    </span>
  </h4>
  {#if grid}
    <div class="grid">
      {#each games.slice(0, shown) as g (gameKey(g))}<GameCard game={g} {onpick} {showFortnight} />{/each}
    </div>
    {#if shown < games.length}<button class="btn ghost page" onclick={showMore}>Show {Math.min(PAGE, games.length - shown)} more</button>{/if}
  {:else}
    <!-- Only the cards near the viewport are mounted; the track keeps the full scroll width. -->
    <div class="row" {@attach track}>
      <div class="track" style:width="{full}px" style:padding-left="{r.start * (CARD + GAP)}px">
        {#each games.slice(r.start, r.end) as g (gameKey(g))}
          <div class="slot"><GameCard game={g} {onpick} {showFortnight} /></div>
        {/each}
      </div>
    </div>
  {/if}
</section>

<style>
  .shelf { margin-top: 20px; }
  h4 { margin: 0 0 10px; font-size: 13px; font-weight: 600; color: var(--muted); letter-spacing: .06em; text-transform: uppercase; display: flex; justify-content: space-between; align-items: center; }
  .n { margin-left: 6px; font-family: var(--mono); color: var(--dim); }
  .more { border: 0; background: none; color: var(--muted); cursor: pointer; font-size: 12.5px; font-weight: 500; letter-spacing: 0; text-transform: none; padding: 2px 6px; border-radius: 8px; }
  .more:hover, .chev:hover { color: var(--fg); }
  /* the controller's key for this button, on the shelf it would act on */
  .key { display: none; }
  :global([data-pad]) .shelf:focus-within .key { display: inline-block; width: 16px; margin-right: 6px; border: 1px solid; border-radius: 50%; font: 700 10px/14px var(--mono); text-align: center; }
  .acts { display: flex; gap: 4px; align-items: center; }
  .chev { border: 1px solid var(--line); background: var(--panel); color: var(--muted); cursor: pointer; width: 26px; height: 26px; border-radius: 8px; display: grid; place-items: center; padding: 0; }
  .chev:not(.r) :global(svg) { transform: scaleX(-1); }
  .chev[aria-disabled='true'] { opacity: .35; cursor: default; }
  /* the padding is room for the lift, the focus ring and the running ring, which the scroller would clip */
  .row { overflow-x: auto; overscroll-behavior-x: contain; padding: 14px 6px 8px; margin: -14px -6px 0; scroll-padding-inline: 60px; }
  .track { display: flex; gap: 14px; }
  .slot { flex: 0 0 138px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 16px; }
  .page { margin: 16px auto 0; display: flex; }
</style>
