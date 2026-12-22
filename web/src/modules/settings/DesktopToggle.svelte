<script lang="ts">
  // Settings > Streaming: Steam Big Picture or the plain desktop. Kept on the machine that plays, not in this browser.
  import { api, ApiError } from '../../state/api';
  import { errMsg } from '../../state/errMsg';
  import { host } from '../../state/host';
  import { selected } from '../../state/machines';
  import { toastError } from '../../shell/Toasts.svelte';
  import Card from '../../ui/Card.svelte';

  let on = $state(false);
  let load = $state<'loading' | 'ready' | 'old' | 'error'>('loading');
  let why = $state('');
  let saving = $state(false);
  let turn = 0; // another machine was picked while this one was asked: its answer is dropped

  async function read() {
    const mine = ++turn;
    load = 'loading';
    try {
      const p = await api.play();
      if (mine === turn) (on = p.desktop), (load = 'ready');
    } catch (e) {
      if (mine !== turn) return;
      load = e instanceof ApiError && e.status === 404 ? 'old' : 'error';
      why = errMsg(e);
    }
  }
  $effect(() => {
    $selected;
    void read();
  });

  async function save(box: HTMLInputElement) {
    const mine = turn;
    saving = true;
    try {
      const p = await api.putDesktop(box.checked);
      if (mine === turn) on = p.desktop;
    } catch (e) {
      toastError('change it', e);
    } finally {
      saving = false;
      box.checked = on;
    }
  }
  const name = $derived($host?.name ?? 'this machine');
</script>

<Card cols={2}>
  <h4>Big Picture</h4>
  <label class="opt"><span>Play without Big Picture <small class="lab">for mouse and keyboard</small></span>
    <input type="checkbox" checked={on} disabled={load !== 'ready' || saving} onchange={(e) => save(e.currentTarget)} /></label>
  {#if load === 'old'}
    <p class="note" role="status">Brisk on {name} is too old for this. Update it first.</p>
  {:else if load === 'error'}
    <p class="note" role="alert">Could not read this from {name}: {why} <button type="button" class="again" onclick={read}>Try again</button></p>
  {:else}
    <p class="note">On: games run on the plain desktop, Steam's windows stay on a workspace of their own, and you come back to the Library when the game ends. Off: games run in Steam Big Picture. Kept on {name}, used from the next stream.</p>
  {/if}
</Card>

<style>
  .opt { display: flex; justify-content: space-between; align-items: center; margin-top: 14px; }
  .opt input { accent-color: var(--accent); width: 18px; height: 18px; }
  .note { margin: 10px 0 0; font-size: 12px; color: var(--muted); }
  .again { background: none; border: 0; padding: 0; color: var(--fg); font: inherit; text-decoration: underline; cursor: pointer; }
</style>
