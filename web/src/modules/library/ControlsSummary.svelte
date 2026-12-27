<script lang="ts">
  // The Controls section of an emulator game's detail panel: a short note and a link into Settings, where the emulator's
  // mapping is edited (docs/plans/2026-10-28-emulator-controls-v2.md, section 1.9). Hidden when hostd has no editor for it.
  import { onMount } from 'svelte';
  import { api, ApiError, type ControllerType } from '../../state/api';

  let { emu = 'dolphin' }: { emu?: string } = $props();
  // What each emulator's card says, and the mapping it asks hostd about.
  const ABOUT: Record<string, { type: ControllerType; text: string }> = {
    dolphin: {
      type: 'classic',
      text: 'Dolphin uses one mapping for every game on this machine. Wii games use the Classic Controller mapping. GameCube games use the GameCube controller mapping.',
    },
    melonds: { type: 'ds', text: 'melonDS uses one mapping for every DS game on this machine.' },
    pcsx2: { type: 'ps2', text: 'PCSX2 uses one mapping for every PS2 game on this machine.' },
    rpcs3: { type: 'ps3', text: 'RPCS3 uses one mapping for every PS3 game on this machine.' },
  };
  const id = $derived(emu in ABOUT ? emu : 'dolphin');
  let hidden = $state(false);
  onMount(() => {
    api.emulatorControls(ABOUT[id].type).catch((e) => {
      if (e instanceof ApiError && e.status === 404) hidden = true;
    });
  });
</script>

{#if !hidden}
  <section class="sec" aria-labelledby="ctl-h">
    <h3 id="ctl-h">Controls</h3>
    <p class="lab">{ABOUT[id].text}</p>
    <p class="lab"><a class="link" href="/settings#emulators/{id}/controllers">Edit mappings</a></p>
  </section>
{/if}

<style>
  .sec { padding: 14px 22px 0; display: grid; gap: 8px; }
  h3 { margin: 6px 0 0; font-size: 13px; font-weight: 600; color: var(--muted); letter-spacing: .06em; text-transform: uppercase; }
  .lab { margin: 0; }
  .link { color: var(--accent); }
  .link:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 4px; }
</style>
