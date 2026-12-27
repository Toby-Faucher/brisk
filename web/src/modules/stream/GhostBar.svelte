<script lang="ts">
  import { DASH } from '../../ui/format';
  import { onMount, untrack } from 'svelte';
  import type { Codec, Preset, StreamReq } from '../../state/api';
  import Icon from '../../ui/Icon.svelte';
  import { hevcSupported } from '../../lib/video';
  import { EDGE_PX, HIDE_MS, TOUCH_EDGE_PX, advancedReq, edgeReveal, qualityLine, qualityName, type Advanced, type Live } from './ghostbar';
  import { settings } from '../../state/settings';
  import type { Upload } from './clipboard';
  import type { PadInfo } from '../../lib/gamepad';
  import { batteryText, type Battery } from '../../lib/pad8bitdo';
  import KeysPanel, { pressKey } from './KeysPanel.svelte';
  import type { Send } from './osk';

  let {
    host,
    rttMs,
    preset,
    codec,
    captured,
    clipDenied,
    upload,
    pads = [],
    battery = null,
    padNote = null,
    onfiles,
    statsOn = $bindable(false),
    onvolume,
    micOn,
    onmic,
    oncapture,
    onquality,
    savedFor = null,
    onforget,
    onfullscreen,
    ondisconnect,
    replaySeconds = 0,
    onshot,
    onreplay,
    storesShots = false,
    live = null,
    onkey,
    keysOpen = $bindable(false),
    steamShown = null,
    onview,
    vol = $bindable(70),
    muted = $bindable(false),
    onmenu,
    popped = null,
    onpop,
  }: {
    host: string;
    rttMs: number | null;
    preset: Preset | null;
    codec: Codec | null;
    captured: boolean;
    clipDenied: boolean;
    upload: { u: Upload; queued: number } | null;
    pads?: PadInfo[];
    /** The controller's battery, when the pad tells (lib/padextras.ts). */
    battery?: Battery | null;
    /** One more line for the controller's tip. */
    padNote?: string | null;
    onfiles: (f: File[]) => void;
    statsOn?: boolean;
    onvolume: (v: number) => void;
    micOn: boolean;
    onmic: () => void;
    oncapture: () => void;
    onquality: (r: StreamReq) => void;
    /** The game's name while its quality is saved, else null. */
    savedFor?: string | null;
    onforget: () => void | Promise<void>;
    onfullscreen: () => void;
    ondisconnect: () => void;
    /** Settings' replay buffer length; 0 = off (the button is disabled). */
    replaySeconds?: number;
    onshot: () => void;
    onreplay: () => void;
    /** The game's machine also keeps the screenshot (emulator games). */
    storesShots?: boolean;
    /** What the stream really runs at (size, fps, bitrate), from hostd. */
    live?: Live | null;
    /** One key to the host from the Esc button or the on-screen keys. */
    onkey: Send;
    /** The on-screen keys are open (the page opens them too, from the controller chord). */
    keysOpen?: boolean;
    /** A stream without Big Picture: is Steam on screen instead of the game? Null hides the button. */
    steamShown?: boolean | null;
    onview?: (show: 'steam' | 'game') => void;
    /** Shared with the menu, which shows the same slider. */
    vol?: number;
    muted?: boolean;
    /** `pad`: asked for with a controller. */
    onmenu?: (pad?: boolean) => void;
    /** A DS game: is one of its screens in its own window? Null hides the button. */
    popped?: boolean | null;
    onpop?: () => void;
  } = $props();

  const PRESETS: { id: Preset; label: string }[] = [
    { id: 'auto', label: 'Automatic' },
    { id: 'fast', label: 'Fast' },
    { id: 'balanced', label: 'Balanced' },
    { id: 'crisp', label: 'Crisp' },
  ];

  let bar: HTMLElement;
  let visible = $state(false);
  let menu = $state<null | 'quality' | 'clip'>(null);
  let advanced = $state(false);
  let adv = $state<Advanced>({ res: '1920x1080', fps: 60, bitrateKbps: 20000, codec: 'h264' });
  let hevcOk = $state(false);
  let fileInput = $state<HTMLInputElement>();

  // Pointer state for edgeReveal: last y, whether it is on the bar, when it left the bar or edge.
  let y = 999;
  let hovering = false;
  let inside = false;
  let leftAt = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const update = () => {
    const now = performance.now();
    const isIn = hovering || y <= EDGE_PX;
    if (inside && !isIn) leftAt = now;
    inside = isIn;
    const open = menu !== null || keysOpen;
    visible = edgeReveal(y, visible, hovering, open, now - leftAt);
    clearTimeout(timer);
    if (visible && !isIn && !open) timer = setTimeout(update, HIDE_MS - (now - leftAt) + 5);
  };

  onMount(() => {
    void hevcSupported().then((ok) => (hevcOk = ok));
    const move = (e: MouseEvent) => {
      if (document.pointerLockElement) return; // playing: the bar stays away
      y = e.clientY;
      hovering = bar.contains(e.target as Node);
      update();
    };
    // A touch near the top edge shows the bar (a finger never hovers); a touch elsewhere lets it go.
    const touch = (e: PointerEvent) => {
      if (e.pointerType !== 'touch' || document.pointerLockElement) return;
      hovering = bar.contains(e.target as Node);
      y = e.clientY <= TOUCH_EDGE_PX ? 0 : e.clientY;
      update();
    };
    const lock = () => {
      if (!document.pointerLockElement) return;
      menu = null;
      keysOpen = false;
      hovering = false;
      y = 999;
      visible = false;
    };
    document.addEventListener('mousemove', move, { passive: true });
    document.addEventListener('pointerlockchange', lock);
    document.addEventListener('pointerdown', touch, { passive: true });
    return () => {
      document.removeEventListener('pointerdown', touch);
      clearTimeout(timer);
      document.removeEventListener('mousemove', move);
      document.removeEventListener('pointerlockchange', lock);
    };
  });

  $effect(() => onvolume(muted ? 0 : vol / 100));

  // Opened by the page (controller chord) too: the other menus close and the bar stays out.
  $effect(() => {
    if (keysOpen) menu = null;
    untrack(update);
  });
  const toggleKeys = () => {
    keysOpen = !keysOpen;
    update();
  };
  const toggle = (m: 'quality' | 'clip') => {
    keysOpen = false;
    menu = menu === m ? null : m;
    if (menu === 'quality') adv.codec = codec ?? 'h264'; // start from the live codec
    update();
  };
  const pick = (p: Preset) => {
    menu = null;
    update();
    if (p !== preset) onquality({ preset: p });
  };
  const applyAdvanced = () => {
    menu = null;
    update();
    onquality(advancedReq(adv));
  };
  let qualityBtn: HTMLButtonElement;
  const forget = async () => {
    await onforget();
    qualityBtn?.focus(); // the Forget button is gone now
  };
</script>

<div
  class="bar glass"
  class:on={visible}
  bind:this={bar}
  role="toolbar"
  aria-label="Stream controls"
  tabindex="-1"
  onfocusin={() => ((hovering = true), update())}
  onfocusout={(e) => {
    if (!bar.contains(e.relatedTarget as Node)) (hovering = false), update();
  }}
  onkeydown={(e) => {
    if (e.key === 'Escape' && (menu || keysOpen)) (menu = null), (keysOpen = false), update();
  }}
>
  <span class="hostchip"><span class="dot"></span><b>{host}</b><span class="mono muted">{rttMs === null ? DASH : `${rttMs.toFixed(0)} ms`}</span></span>
  {#if pads.length}
    <!-- Not a live region (it would announce every replug); the tooltip text is in the DOM. -->
    <span class="padchip">
      <Icon name="pad" />{#if battery}<span class="mono bat" class:low={battery.percent <= 15 && !battery.charging}>{battery.percent}%</span>{/if}
      <span class="tip">{[...pads.map((p) => `Controller: ${p.name} · slot ${p.slot + 1}`), battery && `Battery ${batteryText(battery)}`, padNote].filter(Boolean).join(' / ')}</span>
    </span>
  {/if}
  <span class="sep"></span>
  <button class="ic" aria-label="Menu" onclick={() => onmenu?.()} style="color:var(--accent)">
    <Icon name="menu" /><span class="tip">Menu · Ctrl+Alt+B</span>
  </button>
  <button class="ic" aria-pressed={muted} aria-label={muted ? 'Unmute' : 'Mute'} onclick={() => (muted = !muted)} style="color:var(--c-power)">
    <Icon name={muted ? 'mute' : 'vol'} /><span class="tip">{muted ? 'Unmute' : 'Mute'}</span>
  </button>
  <input class="vol" type="range" min="0" max="100" bind:value={vol} aria-label="Volume" />
  <button class="ic" aria-pressed={micOn} aria-label={micOn ? 'Turn mic off' : 'Turn mic on'} onclick={onmic} style="color:var(--c-power)">
    <Icon name={micOn ? 'mic' : 'micoff'} /><span class="tip">{micOn ? 'Mic on: the host hears you' : 'Mic off'}</span>
  </button>
  <button class="ic" aria-pressed={captured} aria-label="Keyboard capture" onclick={oncapture} style="color:var(--c-stream)">
    <Icon name="kbd" /><span class="tip">{captured ? 'Release keyboard and mouse' : 'Capture keyboard and mouse · hold Esc to release'}</span>
  </button>
  <button
    class="ic esc mono"
    aria-label="Send Esc"
    style="color:var(--c-stream)"
    {@attach pressKey(
      () => onkey('Escape', true, 0),
      () => onkey('Escape', false, 0),
    )}>Esc<span class="tip">Send Esc to the game · hold Esc to release the mouse</span></button
  >
  <button class="ic" aria-expanded={keysOpen} aria-label="On-screen keys" onclick={toggleKeys} style="color:var(--c-stream)">
    <Icon name="keys" /><span class="tip">On-screen keys · F1 to F12, Tab, arrows</span>
  </button>
  <button class="ic" aria-expanded={menu === 'clip'} aria-label="Clipboard and files" onclick={() => toggle('clip')} style="color:var(--c-lib)">
    <Icon name="clip" /><span class="tip">Clipboard · drop files</span>
  </button>
  <button class="ic" aria-expanded={menu === 'quality'} aria-label="Quality" bind:this={qualityBtn} onclick={() => toggle('quality')} style="color:var(--c-agent)">
    <Icon name="quality" /><span class="tip">Quality: {qualityName(preset, live)}</span>
  </button>
  <button class="ic" aria-label="Screenshot" onclick={onshot} style="color:var(--c-stream)">
    <Icon name="shot" /><span class="tip">Screenshot{storesShots ? ' · kept with the game' : ''} · Ctrl+Alt+S</span>
  </button>
  <button class="ic" aria-label={replaySeconds ? `Save last ${replaySeconds} s` : 'Save replay (off)'} disabled={!replaySeconds} onclick={onreplay} style="color:var(--c-lib)">
    <Icon name="replay" /><span class="tip">{replaySeconds ? `Save last ${replaySeconds} s · Ctrl+Alt+R` : 'Replay buffer is off (Settings)'}</span>
  </button>
  <button class="ic" aria-pressed={statsOn} aria-label="Stats" onclick={() => (statsOn = !statsOn)} style="color:var(--accent)">
    <Icon name="chart" /><span class="tip">Stats</span>
  </button>
  {#if steamShown !== null}
    <button class="ic word" onclick={() => onview?.(steamShown ? 'game' : 'steam')} style="color:var(--c-lib)">
      {steamShown ? 'Back to game' : 'Show Steam'}<span class="tip" aria-hidden="true">{steamShown ? 'Steam stays open' : 'The game keeps running'}</span>
    </button>
  {/if}
  {#if popped !== null}
    <button class="ic" aria-pressed={popped} aria-label={popped ? 'Put the DS screen back' : 'Pop out a DS screen'} onclick={() => onpop?.()} style="color:var(--c-stream)">
      <Icon name={popped ? 'popin' : 'popout'} /><span class="tip">{popped ? 'Put the DS screen back' : 'Pop out a DS screen'}</span>
    </button>
  {/if}
  <button class="ic" aria-label="Fullscreen" onclick={onfullscreen} style="color:var(--c-set)">
    <Icon name="full" /><span class="tip">Fullscreen</span>
  </button>
  <span class="sep"></span>
  <button class="ic" aria-label="Stop stream" onclick={ondisconnect} style="color:var(--bad)">
    <Icon name="power" /><span class="tip">Stop stream</span>
  </button>

  {#if keysOpen}
    <div class="menu glass">
      <KeysPanel send={onkey} onclose={() => ((keysOpen = false), update())} onmenu={onmenu && ((pad) => ((keysOpen = false), update(), onmenu(pad)))} />
    </div>
  {:else if menu === 'quality'}
    <div class="menu glass" role="dialog" aria-label="Quality">
      <div class="chips">
        {#each PRESETS as p (p.id)}
          <button class="chip" aria-pressed={preset === p.id} onclick={() => pick(p.id)}>{p.label}</button>
        {/each}
        <button class="chip" aria-pressed={advanced || preset === 'custom'} aria-expanded={advanced} onclick={() => (advanced = !advanced)}>Advanced…</button>
      </div>
      <p class="mono muted line">{qualityLine(preset, codec, live)}</p>
      <!-- The live region is always rendered (empty first) so the screen reader announces the text when it appears. -->
      <p class="line muted saved">
        <span role="status" aria-live="polite">{savedFor ? `Saved for ${savedFor}` : ''}</span>
        {#if savedFor}<button class="forget" onclick={forget}>Forget for this game</button>{/if}
      </p>
      {#if advanced}
        <div class="adv">
          <label>Resolution
            <select bind:value={adv.res}>
              <option value="1280x720">1280×720</option>
              <option value="1920x1080">1920×1080</option>
              <option value="2560x1440">2560×1440</option>
            </select>
          </label>
          <label>Frame rate
            <select bind:value={adv.fps}>
              <option value={30}>30 fps</option>
              <option value={60}>60 fps</option>
              <option value={120}>120 fps</option>
            </select>
          </label>
          <label>Bitrate (kbps)
            <input type="number" min="1000" max="150000" step="1000" bind:value={adv.bitrateKbps} />
          </label>
          <label>Codec
            <select bind:value={adv.codec}>
              <option value="h264">H.264</option>
              <option value="hevc" disabled={!hevcOk}>{hevcOk ? 'HEVC' : 'HEVC (not supported on this browser)'}</option>
            </select>
          </label>
          <button class="btn sm" onclick={applyAdvanced}>Apply</button>
        </div>
      {/if}
    </div>
  {:else if menu === 'clip'}
    <div class="menu glass" role="dialog" aria-label="Clipboard and files">
      <label class="opt"><span>Clipboard sync <small class="muted">text and images, both ways</small></span>
        <input type="checkbox" checked={$settings.clipboardSync} onchange={(e) => settings.update((s) => ({ ...s, clipboardSync: e.currentTarget.checked }))} />
      </label>
      {#if $settings.clipboardSync && clipDenied}
        <p class="line warn">Allow clipboard access: click the icon left of the address, then Clipboard: Allow.</p>
      {/if}
      <p class="line muted">Files go to ~/Downloads/brisk on {host}. Drop them on the stream, or:</p>
      <button class="btn ghost sm" onclick={() => fileInput?.click()}>Send files…</button>
      <input type="file" multiple hidden bind:this={fileInput} onchange={(e) => (onfiles(Array.from(e.currentTarget.files ?? [])), (e.currentTarget.value = ''))} />
      {#if upload}
        <p class="line mono">{upload.u.name} · {upload.u.total ? Math.floor((upload.u.loaded / upload.u.total) * 100) : 100}%{upload.queued ? ` · ${upload.queued} more` : ''}</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .bar { position: fixed; top: 14px; left: 50%; transform: translateX(-50%) translateY(-90px); padding: 6px 8px; display: flex; align-items: center; gap: 2px; transition: transform .3s var(--ease), opacity 0s .3s; z-index: 35; border-radius: 999px; opacity: 0; }
  /* parked: not drawn (its shadow reached into the picture) and no endless pulse; opacity keeps its buttons focusable */
  .bar:not(.on) .dot { animation: none !important; }
  /* enter on the settle spring, leave faster (the transition of the state being entered applies) */
  .bar.on { opacity: 1; transform: translateX(-50%) translateY(0); transition: transform var(--spring-settle-dur) var(--spring-settle); }
  .hostchip { display: inline-flex; align-items: center; gap: 8px; padding: 0 10px; white-space: nowrap; }
  .hostchip b { font-weight: 600; }
  .padchip { position: relative; display: flex; align-items: center; justify-content: center; gap: 5px; min-width: 30px; height: 34px; color: var(--fg); }
  .bat { font-size: 12px; color: var(--muted); }
  .bat.low { color: var(--warn); }
  .padchip:hover .tip { opacity: 1; transform: translateX(-50%); }
  .ic { width: 34px; height: 34px; border-radius: 11px; display: grid; place-items: center; border: 0; background: transparent; cursor: pointer; position: relative; transition: background .18s, transform .2s var(--ease); }
  .ic:hover { background: color-mix(in srgb, #fff 10%, transparent); transform: translateY(-1px); }
  .ic[aria-pressed='true'], .ic[aria-expanded='true'] { background: color-mix(in srgb, var(--accent) 22%, transparent); }
  .tip { position: absolute; top: calc(100% + 8px); left: 50%; transform: translateX(-50%) translateY(-4px); background: #000c; color: #fff; font-size: 11.5px; padding: 3px 8px; border-radius: 7px; white-space: nowrap; opacity: 0; pointer-events: none; transition: all .18s var(--ease); }
  .ic:disabled { opacity: .4; cursor: default; }
  .ic:disabled:hover { background: transparent; transform: none; }
  .ic:hover .tip, .ic:focus-visible .tip { opacity: 1; transform: translateX(-50%); }
  .ic[aria-expanded='true'] .tip { opacity: 0; }
  .esc { width: auto; padding: 0 8px; font-size: 12px; font-weight: 600; touch-action: manipulation; }
  .word { width: auto; padding: 0 10px; font-size: 12.5px; font-weight: 600; white-space: nowrap; }
  .sep { width: 1px; height: 20px; background: color-mix(in srgb, #fff 14%, transparent); margin: 0 4px; }
  .vol { width: 90px; accent-color: var(--accent); height: 4px; }
  .menu { position: absolute; top: calc(100% + 10px); left: 50%; transform: translateX(-50%); padding: 12px; min-width: 320px; display: grid; gap: 10px; animation: drop .3s var(--ease); }
  @keyframes drop { from { opacity: 0; transform: translateX(-50%) translateY(-6px); } }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; }
  .chip { display: inline-flex; padding: 5px 11px; border-radius: 999px; background: color-mix(in srgb, #fff 8%, transparent); font-size: 12.5px; border: 0; cursor: pointer; transition: background .18s; }
  .chip:hover { background: color-mix(in srgb, #fff 14%, transparent); }
  .chip[aria-pressed='true'] { background: color-mix(in srgb, var(--accent) 24%, transparent); box-shadow: 0 0 0 1px color-mix(in srgb, var(--accent) 60%, transparent) inset; }
  .line { margin: 0; font-size: 12px; }
  .saved { display: flex; gap: 10px; align-items: baseline; justify-content: space-between; }
  .forget { background: none; border: 0; padding: 0; color: var(--muted); font: inherit; text-decoration: underline; cursor: pointer; }
  .forget:hover, .forget:focus-visible { color: var(--fg); }
  .warn { color: var(--warn); }
  .opt { display: flex; justify-content: space-between; align-items: center; gap: 12px; font-size: 13px; }
  .opt input { accent-color: var(--accent); width: 18px; height: 18px; }
  .adv { display: grid; grid-template-columns: 1fr 1fr; gap: 8px 10px; align-items: end; }
  .adv label { display: grid; gap: 4px; font-size: 12px; color: var(--muted); }
  .adv select, .adv input { background: var(--panel2); color: var(--fg); border: 1px solid var(--line); border-radius: 9px; padding: 5px 8px; font: inherit; font-size: 12.5px; }
  .btn.sm { padding: 6px 12px; font-size: 12.5px; border-radius: 9px; justify-content: center; }
</style>
