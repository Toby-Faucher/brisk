<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { cssSafe, findGame, gameKey } from '../../state/gameId';
  import { enter } from '../../shell/reveal';
  import { navigate } from 'astro:transitions/client';
  import { api, type Game } from '../../state/api';
  import { games, gamesFailed, refreshGames, watchGames } from '../../state/games';
  import { startGame, watchPrefs } from '../../state/prefs';
  import { notes, watchNotes } from '../../state/notes';
  import { watchRemap } from '../../state/remap';
  import { hubDown } from '../../state/machines';
  import TagChip from './TagChip.svelte';
  import { toast, toastError } from '../../shell/Toasts.svelte';
  import Icon from '../../ui/Icon.svelte';
  import Dropdown from '../../ui/Dropdown.svelte';
  import { glideSwap, splitIn } from '../../ui/motion';
  import AddGame from './AddGame.svelte';
  import GameDetail from './GameDetail.svelte';
  import Hero from './Hero.svelte';
  import Shelf from './Shelf.svelte';
  import { libraryKeys } from '../../shell/pageNav';
  import { placeFor, savePlace, type Place, type ShelfPlace } from './place';
  import { almostDone, backlog, filterBySystem, filterByTag, filterGames, pickRandom, searchGames, shelves, SMART_TAGS, sortGames, systemsIn, type Filter, type Sort } from './library';

  const FILTERS: [Filter, string][] = [['all', 'All'], ['installed', 'Installed'], ['not-installed', 'Not installed'], ['recent', 'Recent']];
  const SORTS: [Sort, string][] = [['default', 'Default order'], ['az', 'A-Z'], ['most-played', 'Most played'], ['last-played', 'Last played']];
  // Coming back (from a game, Settings...): everything as it was left, and nothing animates in again.
  const back = typeof location === 'undefined' ? null : placeFor(location.search);
  const places: Record<string, ShelfPlace> = back?.shelves ?? {};
  const at = (shelf: string) => (places[shelf] ??= { left: 0, grid: false, shown: 60 });
  let q = $state(back?.q ?? '');
  let sort = $state<Sort>(back?.sort ?? 'default');
  let f = $state<Filter>(back?.f ?? 'all');
  let busy = $state<string | null>(null);
  // The game in the detail panel; looked up in the live list so a refresh updates it (running, installed) in place.
  let open = $state<Game | null>(null);
  const shownGame = $derived(open && (findGame($games?.games ?? [], gameKey(open)) ?? open));

  // Tag filter: one tag at a time, on top of the filter chips and search. A tag that is gone stops filtering.
  let tagPick = $state<string | null>(null);
  const tagF = $derived(tagPick && ($notes.tags[tagPick] || SMART_TAGS.some((t) => t.id === tagPick)) ? tagPick : null);
  const usedTags = $derived(Object.entries($notes.tags).filter(([id]) => id === tagF || Object.values($notes.games).some((g) => g.tags.includes(id))));
  // Automatic tags: only the ones that match at least one game (or are picked), with their counts.
  const smart = $derived(SMART_TAGS.map((t) => ({ t, n: ($games?.games ?? []).filter(t.test).length })).filter((x) => x.n || x.t.id === tagF));

  // System filter: one at a time, on top of the others; only offered with more than one system, and one that is gone stops filtering.
  let sysPick = $state<string | null>(back?.system ?? null);
  const systems = $derived(systemsIn($games?.games ?? []));
  const sysF = $derived(systems.length > 1 && systems.some((x) => x.id === sysPick) ? sysPick : null);

  const shown = $derived(sortGames(searchGames(filterByTag(filterBySystem(filterGames($games?.games ?? [], f), sysF), $notes, tagF), q), sort));
  const s = $derived(shelves(shown, sort === 'default' && !q.trim())); // a search or a picked sort keeps its own order;
  const bare = $derived(!q.trim() && f === 'all' && !tagF && !sysF);
  const backlogShelf = $derived(bare ? backlog(shown) : []);
  const almostShelf = $derived(bare ? almostDone(shown) : []);
  const surprise = () => {
    const g = pickRandom(shown);
    if (g) open = g;
  };
  const hero = $derived(q.trim() ? null : s.hero);

  // Skeleton -> content: when the games first arrive the hero, shelf headers and first cards get the load entrance
  // (once per mount; scrolling a shelf or paging it mounts cards that never animate).
  let arrived = false;
  // Cards pop in (Shelf, anime.js) when the games first arrive and on a filter chip, tag chip or sort change; never per keystroke.
  let pop = $state({ n: 0, at: 0 });
  const popCards = () => (pop = { n: pop.n + 1, at: performance.now() });
  $effect(() => {
    if (!$games || arrived) return;
    arrived = true;
    if (!back) popCards();
    void tick().then(() => (enter(), back && comeBack(back)));
  });

  // The hero title rises word by word once per page mount: not again when the hero remounts (search cleared, data refresh).
  let titled = !!back;
  const titleIn = (h: HTMLElement) => {
    if (!titled) return (titled = true), splitIn(h);
  };

  let body: HTMLElement | undefined = $state();

  const cardAt = (el: Element | null | undefined): Place['card'] => {
    const gid = el?.closest<HTMLElement>('[data-gid]')?.dataset.gid;
    const shelf = el?.closest<HTMLElement>('[data-shelf]')?.dataset.shelf;
    return gid && shelf ? { shelf, gid } : null;
  };
  const focusCard = (c: Place['card']) =>
    c && body?.querySelector<HTMLElement>(`[data-shelf="${c.shelf}"] [data-gid="${CSS.escape(c.gid)}"] .g`)?.focus({ preventScroll: true });
  function comeBack(p: Place) {
    scrollTo({ top: p.y, behavior: 'instant' });
    focusCard(p.card);
  }
  // A card that moves (a game that started goes first) loses the focus with it: give it back.
  $effect.pre(() => {
    void $games;
    const c = cardAt(document.activeElement);
    if (c) void tick().then(() => document.activeElement === document.body && focusCard(c));
  });
  let opener: Element | null = null; // the card behind the open panel
  // The router is about to swap the page: this one is still here, so its scroll place is too.
  function leave(e: Event) {
    const to = (e as Event & { to?: URL }).to?.pathname ?? '';
    savePlace({ q, f, sort, tag: tagPick, system: sysPick, y: scrollY, shelves: $state.snapshot(places), card: cardAt(open ? opener : document.activeElement) }, to, location.pathname);
  }
  let chips: HTMLElement | undefined = $state();

  // Plain swap: the results cross-fade quickly, at most once per 150 ms so typing never strobes.
  let fadedAt = 0;
  function fade() {
    const now = performance.now();
    if (!body || now - fadedAt < 150 || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    fadedAt = now;
    body.animate({ opacity: [0.3, 1] }, { duration: 140, easing: 'cubic-bezier(.2,.8,.2,1)' });
  }

  // Filter chips: a view transition. Cards in an open "Show all" grid that are on screen get a name (vt-<id>) and
  // glide to their new place; virtualised shelf rows are never named. Names come off when it ends. Skipped (plain
  // swap) without support, with reduced motion or during the router's own transition. A second click skips ours first.
  // Not on search: measured in headless Chrome it made the slowest key 3-4x slower (docs/ui-notes.md, Platform features).
  let vt: ViewTransition | null = null;
  const named = new Set<HTMLElement>();
  const unname = () => (named.forEach((el) => (el.style.viewTransitionName = '')), named.clear());
  const nameCards = () => {
    const els = [...(body?.querySelectorAll<HTMLElement>('.grid [data-gid]') ?? [])].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.bottom > 0 && r.top < innerHeight;
    });
    for (const el of els.filter((e) => !named.has(e)).slice(0, 60 - named.size)) (el.style.viewTransitionName = `vt-${cssSafe(el.dataset.gid ?? '')}`), named.add(el);
  };
  function pickFilter(id: Filter) {
    const update = () => glideSwap(chips, '[aria-pressed="true"]', () => ((f = id), popCards()));
    vt?.skipTransition();
    unname();
    if (!document.startViewTransition || matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.hasAttribute('data-astro-transition'))
      return void (update(), fade());
    nameCards();
    const t = (vt = document.startViewTransition({ update: async () => (update(), fade(), await tick(), nameCards()), types: ['library'] }));
    // skipped, aborted or a failed update: the promises reject; names come off either way (only the latest one's)
    const done = () => void (vt === t && ((vt = null), unname()));
    t.ready.catch(() => {});
    t.updateCallbackDone.catch(() => {});
    t.finished.then(done, done);
  }

  // ?tag= (Home tag card, command menu): an unknown id filters nothing (tagF). ?open=<id> (command menu) opens that
  // game's panel once its list is known, then drops the param so a reload does not reopen it.
  let wantOpen = $state<string | null>(null);
  // A chip change keeps ?tag= in step (same entry, other params and hash kept) so a reload does not bring the old filter back.
  function pickTag(id: string | null) {
    tagPick = id;
    const p = new URLSearchParams(location.search);
    if (id) p.set('tag', id);
    else p.delete('tag');
    const qs = p.toString();
    history.replaceState(history.state, '', location.pathname + (qs ? `?${qs}` : '') + location.hash);
  }
  function readParams() {
    const p = new URLSearchParams(location.search);
    if (back) pickTag(back.tag);
    else tagPick = p.get('tag');
    if (p.has('open')) {
      wantOpen = p.get('open');
      p.delete('open');
      const qs = p.toString();
      history.replaceState(history.state, '', location.pathname + (qs ? `?${qs}` : '') + location.hash);
    }
  }
  $effect(() => {
    if (wantOpen == null) return;
    if ($gamesFailed && !$games) return void (wantOpen = null); // no usable list; a failed refresh that left the old list still opens it
    if (!$games) return;
    open = findGame($games.games, wantOpen) ?? open; // an unknown id is ignored; a number finds a Steam game under its id too
    wantOpen = null;
  });

  onMount(() => {
    readParams();
    const offGames = watchGames(window, back ? 2000 : undefined); // back from a game: what runs and what was played has changed
    const offPrefs = watchPrefs();
    const offNotes = watchNotes();
    const offRemap = watchRemap();
    document.addEventListener('astro:before-swap', leave);
    const offNav = libraryKeys();
    return () => (offNav(), document.removeEventListener('astro:before-swap', leave), offGames(), offPrefs(), offNotes(), offRemap());
  });

  let refreshing = $state(false);
  async function refreshLibrary() {
    if (refreshing) return;
    refreshing = true;
    if (!(await refreshGames({ force: true }))) toast('Could not refresh the library', { error: true });
    refreshing = false;
  }

  async function run(g: Game, verb: string, task: () => Promise<unknown>) {
    if (busy != null) return;
    busy = gameKey(g);
    try {
      await task();
    } catch (e) {
      toastError(`${verb} ${g.name}`, e);
    } finally {
      busy = null;
    }
  }

  // Enter opens the first result; Escape clears.
  function searchKey(e: KeyboardEvent & { currentTarget: HTMLInputElement }) {
    if (e.key === 'Escape' && q) (q = ''), e.currentTarget.blur(), fade();
    const first = s.installed[0] ?? s.notInstalled[0];
    if (e.key === 'Enter' && !e.isComposing && q.trim() && first) e.preventDefault(), pick(first); // or this same press lands on the panel's Play
  }

  function pick(g: Game) {
    opener = document.activeElement;
    open = g; // a card only opens the panel: Play and Install live there
  }

  const play = (g: Game) =>
    run(g, 'start', async () => {
      await startGame(g, toast);
      await navigate('/stream');
    });

  const install = (g: Game) =>
    run(g, 'install', async () => {
      await api.install(gameKey(g));
      toast(`Installing ${g.name}. Steam will show progress`);
      void refreshGames();
    });
</script>

<div class="top reveal">
  <h2>Library</h2>
  <label class="search"><Icon name="search" size={16} /><input type="search" bind:value={q} oninput={fade} onkeydown={searchKey} placeholder="Search games" aria-label="Search games" /></label>
  <AddGame />
  <button class="btn ghost" aria-disabled={!shown.length} title={shown.length ? 'Open a random game from the list below' : 'No game matches the current filters'} onclick={() => shown.length && surprise()}>Surprise me</button>
</div>
<div class="filters reveal" role="group" aria-label="Filter games" bind:this={chips}>
  {#each FILTERS as [id, label] (id)}<button class="fchip" aria-pressed={f === id} onclick={() => pickFilter(id)}>{label}</button>{/each}
  {#if systems.length > 1}
    <span class="sys" role="group" aria-label="Filter by system">
      {#each systems as { id, name } (id)}<button class="fchip" aria-pressed={sysF === id} onclick={() => ((sysPick = sysF === id ? null : id), fade(), popCards())}>{name}</button>{/each}
    </span>
  {/if}
  <span class="sort">
    <button class="btn ghost rf" class:spin={refreshing} aria-label="Refresh library" title="Ask Steam for a fresh game list" aria-busy={refreshing} aria-disabled={refreshing} onclick={refreshLibrary}><Icon name="replay" size={15} /></button><Dropdown bind:value={sort} options={SORTS} label="Sort games" onchange={() => (fade(), popCards())} />
  </span>
</div>

{#if smart.length || usedTags.length}
  <div class="filters" role="group" aria-label="Filter by tag">
    {#each smart as { t, n } (t.id)}<button class="fchip tagf auto" aria-pressed={tagF === t.id} onclick={() => (pickTag(tagF === t.id ? null : t.id), fade(), popCards())}><TagChip color={t.color} symbol={t.symbol} bare size={13} />{t.name} <span class="cnt">{n}</span></button>{/each}
    {#each usedTags as [id, t] (id)}<button class="fchip tagf" aria-pressed={tagF === id} onclick={() => (pickTag(tagF === id ? null : id), fade(), popCards())}><TagChip color={t.color} symbol={t.symbol} bare size={13} />{t.name}</button>{/each}
  </div>
{/if}

<div class="body" data-wide bind:this={body}>
  {#if $games && !$games.ownedAvailable}
    <div class="banner" role="status">Could not reach Steam. Showing installed games only for now.</div>
  {/if}

  {#if !$games}
    {#if $gamesFailed}
      <div class="empty">
        <b>Games are not available here</b>
        <p class="lab">Brisk could not reach the host agent on this machine. Start brisk-hostd and try again.</p>
        <button class="btn ghost" onclick={() => refreshGames()}>Try again</button>
      </div>
    {:else if $hubDown}
      <div class="empty" role="status"><b>Brisk is not answering</b><p class="lab">The machine may be off, or this device is not on the tailnet. Your games show up here as soon as it answers.</p></div>
    {:else}
      <!-- the same boxes the games land in: tag chips, hero, a shelf -->
      <div class="skel" role="status" aria-label="Loading games">
        <span class="line"></span>
        <div class="stage"></div>
        <span class="line"></span>
        <div class="cards">{#each { length: 16 } as _}<div></div>{/each}</div>
      </div>
    {/if}
  {:else if !$games.games.length}
    <div class="empty"><b>No games yet</b><p class="lab">Your Steam games show up here. For Wii, DS or PS3 games, use Add game at the top.</p></div>
  {:else}
    {#if hero}<Hero game={hero} busy={busy === gameKey(hero)} onplay={play} ondetails={pick} titleIn={titleIn} />{/if}
    {#if s.fortnight.length && bare}<Shelf title="Played this fortnight" games={s.fortnight} onpick={pick} showFortnight {pop} place={at('Played this fortnight')} />{/if}
    {#if s.installed.length}<Shelf title="Installed" games={s.installed} onpick={pick} {pop} place={at('Installed')} />{/if}
    {#if almostShelf.length}<Shelf title="Almost done" games={almostShelf} onpick={pick} {pop} place={at('Almost done')} />{/if}
    {#if backlogShelf.length}<Shelf title="Backlog" games={backlogShelf} onpick={pick} {pop} place={at('Backlog')} />{/if}
    {#if s.notInstalled.length}<Shelf title="Not installed" games={s.notInstalled} onpick={pick} {pop} place={at('Not installed')} />{/if}
    {#if !s.installed.length && !s.notInstalled.length}
      <div class="empty"><b>Nothing here</b><p class="lab">{q.trim() ? `No game matches “${q.trim()}”.` : 'Try another filter.'}</p>
        <button class="btn ghost" onclick={() => ((q = ''), (f = 'all'), (sysPick = null), pickTag(null))}>Clear search and filter</button>
      </div>
    {/if}
  {/if}
</div>

{#if shownGame}<GameDetail game={shownGame} busy={busy === gameKey(shownGame)} onclose={() => (open = null)} onplay={play} oninstall={install} />{/if}

<style>
  .top { display: flex; align-items: center; gap: 12px; padding: 0 2px 14px; border-bottom: 1px solid var(--line); flex-wrap: wrap; }
  h2 { font-size: 18px; letter-spacing: -.02em; }
  .filters { isolation: isolate; display: flex; gap: 6px; padding: 12px 0 0; flex-wrap: wrap; }
  .fchip { position: relative; padding: 5px 12px; border-radius: 999px; border: 1px solid var(--line); background: transparent; color: var(--muted); cursor: pointer; font-size: 13px; transition: color .2s var(--ease), border-color .2s var(--ease); }
  .fchip:hover { color: var(--fg); border-color: var(--line-hover); }
  /* the selected fill is a pseudo-element, so it can glide between chips (motion glideSwap) */
  .fchip[aria-pressed='true'] { border-color: transparent; color: var(--fg); }
  .fchip[aria-pressed='true']::before { content: ''; position: absolute; inset: -1px; z-index: -1; border-radius: inherit; background: color-mix(in srgb, var(--accent) 20%, transparent); border: 1px solid var(--accent); transform-origin: 0 0; }
  .auto { border-style: dashed; }
  .cnt { color: var(--muted); font-size: 12px; }
  .tagf { display: inline-flex; align-items: center; gap: 6px; }
  .sys { --sep: color-mix(in srgb, var(--dim) 50%, transparent); display: flex; flex-wrap: wrap; gap: 6px; padding-left: 13px; margin-left: 7px; background: linear-gradient(var(--sep), var(--sep)) 0 50% / 1px 18px no-repeat; }
  @media (max-width: 1000px) { .sys { padding: 0; margin: 0; background: none; } }
  .sort { margin-left: auto; display: flex; align-items: center; gap: 6px; }
  .rf { padding: 5px 8px; min-height: 0; }
  .spin :global(svg) { animation: rf-spin 1s linear infinite; }
  @keyframes rf-spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: reduce) { .spin :global(svg) { animation: none; } }
  .body { padding-top: 16px; }
  .banner { margin-bottom: 14px; padding: 9px 14px; border-radius: 12px; color: var(--warn); background: color-mix(in srgb, var(--warn) 12%, transparent); border: 1px solid color-mix(in srgb, var(--warn) 30%, transparent); }
  .empty { padding: 48px 0; display: grid; gap: 6px; justify-items: center; text-align: center; }
  .empty b { font-size: 16px; }
  .empty .btn { margin-top: 8px; }
  .skel .line { display: block; width: 220px; height: 18px; margin: 2px 0 24px; border-radius: 9px; background: var(--panel); }
  .skel .stage { height: 269px; margin-bottom: 20px; border-radius: 24px; background: var(--panel); }
  .skel .stage + .line { margin-bottom: 18px; width: 160px; }
  .skel .cards { display: flex; gap: 14px; overflow: hidden; }
  .skel .cards div { flex: 0 0 138px; aspect-ratio: 2 / 3; border-radius: 16px; background: linear-gradient(100deg, var(--panel) 40%, var(--panel2) 50%, var(--panel) 60%) 0 0 / 300% 100%; animation: shimmer 1.4s linear infinite; }
  @keyframes shimmer { to { background-position: -150% 0; } }
</style>
