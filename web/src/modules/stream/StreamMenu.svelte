<script lang="ts">
  // The menu over the stream (Ctrl+Alt+B). Drawn by the page, so the game on the host never notices it.
  import { Command, Dialog } from 'bits-ui';
  import type { Game, SteamNeeds } from '../../state/api';
  import { gameKey } from '../../state/gameId';
  import Icon from '../../ui/Icon.svelte';
  import { steamAsks } from './launch';
  import { menuGames, names, toQuit } from './menu';
  import { padNav } from './padnav';

  let {
    open = $bindable(false),
    pad = false,
    games,
    failed = false,
    streamed,
    stuck = new Set(),
    vol = $bindable(70),
    muted = $bindable(false),
    micOn,
    steamShown = null,
    needs = null,
    onplay,
    onquit,
    onview,
    onmic,
    onshot,
    onstop,
    onback,
    onclosed,
  }: {
    open?: boolean;
    /** Opened with a controller, which then moves in it. Otherwise it keeps playing the game. */
    pad?: boolean;
    /** Null until the list is here. */
    games: Game[] | null;
    failed?: boolean;
    /** The key of the game on the stream, null for the Desktop. */
    streamed: string | null;
    /** Keys of games a quit left running. */
    stuck?: ReadonlySet<string>;
    vol?: number;
    muted?: boolean;
    micOn: boolean;
    /** A stream without Big Picture: is Steam on screen? Null hides the button. */
    steamShown?: boolean | null;
    /** A Steam window waits for an answer. */
    needs?: SteamNeeds | null;
    /** Start `g` after quitting `quit`. */
    onplay: (g: Game, quit: Game[]) => void;
    onquit: (g: Game, force: boolean) => void;
    onview: (show: 'steam' | 'game') => void;
    onmic: () => void;
    onshot: () => void;
    /** Stop the stream and go to the Library. */
    onstop: () => void;
    /** The menu is closing to go back to the stream. `esc`: with the Esc key, which Chrome does not count as a gesture. */
    onback: (esc: boolean) => void;
    /** Closed, exit animation included. */
    onclosed: () => void;
  } = $props();

  let q = $state('');
  let ask = $state<{ game: Game; quit: Game[] } | null>(null);
  $effect(() => {
    if (open) (q = ''), (ask = null);
  });
  const shown = $derived(menuGames(games ?? [], q));
  const asks = $derived(steamShown === false ? needs : null);
  const running = $derived((games ?? []).filter((g) => g.running));

  /** Close for something else than going back to the game. */
  const leave = (then: () => void) => ((open = false), then());
  const back = (esc = false) => (onback(esc), (open = false));

  function pick(g: Game) {
    if (g.running && gameKey(g) === streamed) return back();
    const quit = toQuit(games ?? [], g, streamed);
    if (quit.length) ask = { game: g, quit };
    else leave(() => onplay(g, []));
  }
  const focusIn = (el: HTMLElement) => el.focus();
  const first = (el: HTMLElement) => void (pad || el.focus()); // with a controller "Back to stream" is first, see padNav
</script>

<Dialog.Root bind:open onOpenChangeComplete={(o) => !o && onclosed()}>
  <Dialog.Portal>
    <Dialog.Overlay class="cm-dim" />
    <Dialog.Content
      class="cm glass smenu"
      {@attach padNav({ on: () => pad && open, onback: () => (ask ? (ask = null) : back()) })}
      onOpenAutoFocus={(e) => e.preventDefault() /* the search takes it, see focusIn */}
      onCloseAutoFocus={(e) => e.preventDefault()}
      onInteractOutside={(e) => (e.preventDefault(), back())}
      onEscapeKeydown={(e) => {
        e.preventDefault();
        if (ask) ask = null;
        else back(true);
      }}
    >
      <div class="head">
        <Dialog.Title class="t">Menu</Dialog.Title>
        <button class="btn sm" onclick={() => back()}>Back to stream</button>
      </div>

      {#if ask}
        <div class="ask" role="alertdialog" aria-labelledby="sm-ask" aria-describedby="sm-ask-d">
          <b id="sm-ask">Quit {names(ask.quit)} and start {ask.game.name}?</b>
          <p id="sm-ask-d" class="muted">Unsaved progress may be lost.</p>
          <div class="row">
            <!-- Cancel has the focus: the Enter that picked the game must not also quit the other one -->
            <button class="btn ghost" {@attach focusIn} onclick={() => (ask = null)}>Cancel</button>
            <button class="btn" onclick={() => { const a = ask; if (a) leave(() => onplay(a.game, a.quit)); }}>Quit and start</button>
          </div>
        </div>
      {:else}
        {#if asks}
          <div class="now need">
            <span class="q"><b>Steam needs you</b> <small class="muted">{steamAsks(asks)}</small></span>
            <button class="btn sm" onclick={() => (onview('steam'), back())}>Show Steam</button>
          </div>
        {/if}
        {#each running as g (gameKey(g))}
          <div class="now">
            <span class="dot"></span><span class="n"><b>{g.name}</b> <small class="muted">running</small></span>
            <button class="btn ghost sm" aria-label="Quit {g.name}" onclick={() => leave(() => onquit(g, false))}>Quit</button>
            {#if stuck.has(gameKey(g))}<button class="btn ghost sm" aria-label="Force quit {g.name}" onclick={() => leave(() => onquit(g, true))}>Force quit</button>{/if}
          </div>
        {/each}

        <Command.Root shouldFilter={false} loop label="Search games">
          <Command.Input {@attach first} bind:value={q} placeholder="Play something…" class="cm-in" />
          <Command.List class="cm-list">
            <Command.Viewport class="cm-vp">
              {#each shown as g (gameKey(g))}
                <Command.Item value={gameKey(g)} onSelect={() => pick(g)} class="cm-it">
                  <Icon name="play" /><span>{g.name}</span>{#if g.running}<kbd class="k">Running</kbd>{/if}
                </Command.Item>
              {:else}
                <p class="none muted">{games ? (q.trim() ? 'No installed game matches' : 'No installed games') : failed ? 'Could not get the games from this machine' : 'Loading games…'}</p>
              {/each}
            </Command.Viewport>
          </Command.List>
        </Command.Root>

        <div class="ctl">
          <button class="btn ghost sm" aria-pressed={muted} aria-label={muted ? 'Unmute' : 'Mute'} onclick={() => (muted = !muted)}><Icon name={muted ? 'mute' : 'vol'} size={16} /></button>
          <input type="range" min="0" max="100" bind:value={vol} aria-label="Volume" />
          <button class="btn ghost sm" aria-pressed={micOn} onclick={onmic}><Icon name={micOn ? 'mic' : 'micoff'} size={16} /> {micOn ? 'Mic on' : 'Mic off'}</button>
          <button class="btn ghost sm" onclick={onshot}><Icon name="shot" size={16} /> Screenshot</button>
        </div>
        <div class="ctl">
          {#if steamShown !== null && !asks}
            <button class="btn ghost sm" onclick={() => (onview(steamShown ? 'game' : 'steam'), back())}>{steamShown ? 'Show the game' : 'Show Steam'}</button>
          {/if}
          <button class="btn ghost sm" onclick={() => leave(onstop)}>Stop and go to Library</button>
          <small class="muted keys">Ctrl+Alt+B</small>
        </div>
      {/if}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* A button has the focus: the marked game is not what A or Enter would press. */
  :global(.smenu:has(:is(button, input[type='range']):focus-visible) .cm-it[data-selected]) { opacity: .5; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 6px 6px 8px 12px; }
  .head :global(.t) { margin: 0; font-size: 15px; font-weight: 650; }
  .sm { padding: 6px 12px; font-size: 13px; }
  .now { display: flex; align-items: center; gap: 10px; padding: 6px 6px 6px 12px; }
  .now .n { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .need { padding: 10px 10px 10px 14px; margin: 0 2px 4px; border-radius: 12px; background: color-mix(in srgb, var(--accent) 14%, transparent); }
  .q { flex: 1; min-width: 0; }
  .q small { display: block; }
  .none { margin: 0; padding: 12px; }
  .ctl { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 8px 6px 4px; }
  .ctl input { flex: 1; min-width: 90px; accent-color: var(--accent); }
  .ctl [aria-pressed='true'] { background: color-mix(in srgb, var(--accent) 22%, transparent); }
  .keys { margin-left: auto; padding-right: 6px; font-family: var(--mono); font-size: 12px; }
  .ask { padding: 10px 12px 12px; display: grid; gap: 6px; }
  .ask p { margin: 0; }
  .ask .row { display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px; }
</style>
