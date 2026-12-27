<script lang="ts" module>
  import { api, type Game } from '../state/api';
  import { refreshGames } from '../state/games';
  import { quitFlow } from '../state/quit';
  import { toast } from './Toasts.svelte';

  // One flow for the page: Library, Machines and the command menu share its busy set.
  const flow = quitFlow({ quit: api.quit, refresh: refreshGames, toast });
  /** Appids being quit now: their Quit buttons are aria-disabled. */
  export const quitting = flow.busy;
  /** Appids a quit left running: Ctrl+K offers Force quit. */
  export const stuck = flow.stuck;
  /** The confirm is on screen. */
  export const askingQuit = flow.ask;
  let back: HTMLElement | null = null;
  let byPad = false;

  /** Opens the confirm; focus returns to what had it when the confirm closes. `pad`: asked from the stream's menu with a
   *  controller, which then answers here. (The Library moves its own controller focus in dialogs, library/nav.ts.) */
  export function askQuit(g: Game, force = false, pad = false) {
    byPad = pad;
    back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    flow.request(g, force);
  }
</script>

<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { padNav } from '../modules/stream/padnav';
  const ask = flow.ask;
  // the text stays while the dialog plays its exit (ask is already null then)
  let last = $state($ask);
  $effect.pre(() => void ($ask && (last = $ask)));
  const shown = $derived($ask ?? last);
  const verb = $derived(shown?.force ? 'Force quit' : 'Quit');
</script>

<Dialog.Root bind:open={() => !!$ask, (v) => !v && flow.cancel()}>
  <Dialog.Portal>
    <Dialog.Overlay class="cm-dim rs-dim" />
    <Dialog.Content
      class="rs rs-q glass"
      {@attach padNav({ on: () => byPad, onback: flow.cancel })}
      onCloseAutoFocus={(e) => {
        if (back?.isConnected) {
          e.preventDefault();
          back.focus();
        }
      }}
    >
      {#if shown}
        <Dialog.Title class="rs-t">{verb} {shown.game.name}?</Dialog.Title>
        <Dialog.Description class="lab">{shown.force ? 'It gets 3 seconds to close, then it is stopped. Unsaved progress will be lost.' : 'Unsaved progress may be lost.'}</Dialog.Description>
        <div class="rs-a">
          <Dialog.Close class="btn ghost">Cancel</Dialog.Close>
          <button class="btn" onclick={() => void flow.confirm()}>{verb}</button>
        </div>
      {/if}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* Confirm dialogs (this one and Machines' restart). Mounted on every page, so global here. */
  :global(.rs) { position: fixed; left: 50%; top: 30%; transform: translateX(-50%); width: min(380px, calc(100vw - 32px)); padding: 20px; z-index: 41; display: grid; gap: 6px; }
  /* enter/exit: base.css (CSS only, so fine on /stream too) */
  /* above any panel that opens it (the game detail is .rs at 41, its dim 40; the Achievements dim 42): the confirm's portal can sit earlier in <body> than the panel's */
  :global(.cm-dim.rs-dim) { z-index: 50; }
  :global(.rs.rs-q) { z-index: 51; }
  :global(.rs-t) { font-size: 16px; font-weight: 700; /* rendered as 700 with the old static fonts; 650 would be a new, lighter weight */ }
  :global(.rs-a) { display: flex; gap: 8px; justify-content: flex-end; margin-top: 14px; }
</style>
