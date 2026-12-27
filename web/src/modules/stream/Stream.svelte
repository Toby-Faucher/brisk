<script lang="ts">
  import { onMount } from 'svelte';
  import { get } from 'svelte/store';
  import { navigate } from 'astro:transitions/client';
  import { api, PRESET_NAME, type Game, type PlayInfo, type StreamInfo, type StreamReq } from '../../state/api';
  import { host } from '../../state/host';
  import { ACCENT_HEX, settings } from '../../state/settings';
  import { games, gamesFailed, refreshGames, watchGames } from '../../state/games';
  import { findGame, gameKey, pick, rowKey, storesShots } from '../../state/gameId';
  import { forgetPrefs, matchedSize, prefs, saver, savedBody, startGame, watchPrefs, withDisplay } from '../../state/prefs';
  import { onCommand } from '../../state/commands';
  import { streamOver } from '../../state/update';
  import Smoke from '../../ui/Smoke.svelte';
  import { toast, toastError } from '../../shell/Toasts.svelte';
  import { askingQuit, askQuit, stuck } from '../../shell/QuitDialog.svelte';
  import { errMsg } from '../../state/errMsg';
  import { startVideo } from '../../lib/video';
  import { startAudio } from '../../lib/audio';
  import { startInput } from '../../lib/input';
  import { listener } from '../../lib/listen';
  import workletUrl from '../../lib/audio-worklet.ts?worker&url';
  import { startMic } from '../../lib/mic';
  import micWorkletUrl from '../../lib/mic-worklet.ts?worker&url';
  import { StreamSession, pollLive } from './session';
  import { SeriesUploader } from './series';
  import { holdEsc, type Hold, type Live } from './ghostbar';
  import { ClipSync, browserClipboard, uploadQueue, type Upload } from './clipboard';
  import { clipInWorker, download, fileName, reserveHotkeys, screenshot } from './capture';
  import { keepAwake } from './wakelock';
  import { keepShot } from './hostShot';
  import { enterPlay, pageEnv, releaseKeys } from './keylock';
  import { padChord } from './osk';
  import { anyPressed, padNav } from '../../lib/padnav';
  import { SecondWindow } from '../../lib/second';
  import type { Extra } from '../../lib/pad8bitdo';
  import { extrasSupported, padExtras, type ExtraAction } from '../../lib/padextras';
  import DsPopout from './DsPopout.svelte';
  import { followPlay, steamNeeds } from './launch';
  import GhostBar from './GhostBar.svelte';
  import LaunchNotice from './LaunchNotice.svelte';
  import { quitAll } from './menu';
  import StreamMenu from './StreamMenu.svelte';
  import StatsCard from './StatsCard.svelte';

  /** How long there may be no picture before the pill offers a way out, and before a card asks what to do. */
  let { waits = [3000, 10_000] }: { waits?: [number, number] } = $props();

  // History: 5 s points PUT in the background (never awaited; a failure is dropped).
  const series = new SeriesUploader(api.putSeries);
  const hexBytes = (h: string) => Uint8Array.from(h.match(/../g) ?? [], (b) => parseInt(b, 16));
  const second = new SecondWindow(); // a popped-out DS screen; the input of every connection follows it
  const session = new StreamSession({
    api,
    open: (url, hash) => new WebTransport(url, { serverCertificateHashes: [{ algorithm: 'sha-256', value: hexBytes(hash) }] }),
    audioContext: () => new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' }),
    startVideo: (t, c, onDecode, onFirst) => {
      let first = true;
      return startVideo(t as WebTransport, c, onDecode, (f) => {
        if (first) (first = false), onFirst?.();
        ds?.picture(f);
      });
    },
    startAudio: (t, ctx, out, onPacket) => startAudio(t as WebTransport, ctx as AudioContext, workletUrl, out as unknown as AudioNode, onPacket),
    startMic: (t) => startMic(t as WebTransport, micWorkletUrl),
    replaySeconds: () => get(settings).replaySeconds,
    startInput: (t, c, onpads) =>
      startInput(t as WebTransport, c, onpads, { escToHost: () => kbLocked, padsToPage, second }),
    canvas: () => {
      const c = document.createElement('canvas');
      c.id = 'video';
      c.tabIndex = 0; // it may take the keys over from the last one, before input.ts has it
      return c;
    },
    notify: (text, error) => toast(text, { error }),
    sample: (id, elapsed, delay, fps, mbps) => series.add(id, elapsed, delay, fps, mbps),
  });
  const { state: phase, picture, stats, needsSound, canvasEl, pads, micOn } = session;

  let clipDenied = $state(false);
  const clip = new ClipSync({
    local: browserClipboard(),
    api: { get: api.getClipboard, post: api.postClipboard },
    focused: () => document.hasFocus() && document.visibilityState === 'visible',
    enabled: () => get(settings).clipboardSync && get(phase) === 'live',
    notify: (text, error) => toast(text, { error }),
    onstatus: (s) => (clipDenied = s === 'denied'),
  });
  let upload = $state<{ u: Upload; queued: number } | null>(null);
  let dropping = $state(false);
  const uploads = uploadQueue(api.uploadFile, {
    progress: (u, queued) => (upload = u && { u, queued }),
    done: (_, path) => toast(`Saved ${path}`, { ms: 6000 }),
    error: (name, msg) => toast(`Could not send ${name}: ${msg}`, { error: true }),
  });
  const pct = (u: Upload) => (u.total ? Math.floor((u.loaded / u.total) * 100) : 100);

  // 'boot' = asking hostd; 'idle' = nothing streaming; 'unsupported' = no WebTransport/WebCodecs.
  let page = $state<'boot' | 'idle' | 'unsupported' | 'session'>('boot');
  let statsOn = $state(false);
  let preset = $state<StreamInfo['preset']>(null);
  let codec = $state<StreamInfo['codec']>(null);
  let running = $state<Live | null>(null); // the size, fps and bitrate hostd started the bridge with
  let appid = $state<string | null>(null); // the live game, null for the Desktop
  let captured = $state(false);
  let locked = $state(false); // the stream holds the mouse (Pointer Lock)
  let play = $state<PlayInfo | null>(null); // a stream without Big Picture: the game's progress, and why a stream could not run
  let starting = $state(false);
  let vol = $state(70);
  let muted = $state(false);
  let menuOpen = $state(false);
  let switching = $state<string | null>(null); // another game was picked in the menu: what is happening now
  let leaving = $state(false); // Disconnect: hostd is stopping the stream
  let slow = $state(false); // asking hostd takes long enough to say so
  let doing = $state<string | null>(null); // why there is no picture, when it is not a plain connect
  let menuPad = $state(false); // the menu was opened with a controller, which moves in it
  let follow = $state(0); // bumped by every new stream: an answer about the one before is dropped
  let hold = $state<Hold>({ progress: 0, fired: false });
  let kbLocked = false; // Keyboard Lock holds Esc (and LOCK_KEYS): a tap on Esc goes to the game
  let keysOpen = $state(false); // the on-screen keys; the controller drives them while open
  let destroyed = false;
  let ds = $state<ReturnType<typeof DsPopout>>();
  let popped = $state(false); // a DS screen is in its own window
  let dsShown = $state<string | null>(null); // then: which part of the picture this window shows (CSS variables)
  const HINT_KEY = 'brisk.escHint';
  /** True if `key` was already set in localStorage; sets it. Without storage: true (no repeat nagging). */
  function seen(key: string) {
    try {
      if (localStorage.getItem(key)) return true;
      localStorage.setItem(key, '1');
      return false;
    } catch {
      return true;
    }
  }
  let stage: HTMLElement;

  // The controller is the page's while it moves in the keys, the menu or the quit question, and until the button that
  // closed them is up again: that press is not for the game.
  let padWasOurs = false;
  function padsToPage() {
    if (keysOpen || late === 2 || (menuPad && (menuOpen || $askingQuit))) return (padWasOurs = true);
    return padWasOurs && (padWasOurs = anyPressed());
  }

  $effect(() => {
    if ($phase === 'reconnecting') doing = 'Reconnecting…';
    else if ($phase === 'failed' || $picture) doing = null;
  });
  /** The pill in the middle: said until there is a picture to look at. */
  const waiting = $derived.by(() => {
    if (leaving) return 'Stopping the stream…';
    if (switching) return switching;
    if (page === 'boot' ? !slow : page !== 'session' || play?.error || $phase === 'failed' || $picture) return null;
    return doing ?? `Connecting to ${$host?.name ?? 'the host'}…`;
  });

  // The "Brisk was updated" notice waits until no stream runs here, and the cards then shown reach it with a controller.
  const NOTE = '.toasts .update button';
  $effect(() => {
    const none = page === 'idle' || page === 'unsupported' || (page === 'session' && $phase === 'failed');
    streamOver.set(none && !starting && !switching && !leaving);
    return () => streamOver.set(false);
  });

  // Nothing to look at for a while. A game that is being closed or started has its own time.
  let late = $state<0 | 1 | 2>(0);
  const stalled = $derived(!!waiting && !leaving && !switching);
  $effect(() => {
    if (!stalled) return;
    const t = [setTimeout(() => (late = 1), waits[0]), setTimeout(() => (late = 2), waits[1])];
    return () => (t.forEach(clearTimeout), (late = 0));
  });
  // Chrome starts sound only after a click or a key: any will do, not only the button's.
  $effect(() => {
    if (!$needsSound) return;
    const go = () => void session.resumeSound();
    const on = ['pointerup', 'keydown'] as const;
    for (const e of on) window.addEventListener(e, go, true);
    return () => on.forEach((e) => window.removeEventListener(e, go, true));
  });

  async function boot() {
    page = 'boot';
    slow = false;
    const t = setTimeout(() => (slow = true), 300);
    try {
      await ask();
    } finally {
      clearTimeout(t);
    }
  }

  async function ask() {
    if (!('WebTransport' in window) || !('VideoDecoder' in window)) return void (page = 'unsupported');
    let info: StreamInfo | null;
    try {
      info = await pollLive(api, () => !destroyed);
    } catch (e) {
      toastError('reach the host', e);
      return void (page = 'idle');
    }
    if (!info) return; // left the page while waiting
    if (info.state !== 'live') {
      page = 'idle';
      play = await api.play().catch(() => null); // the last start may have left a reason
      return;
    }
    await enter(info);
  }

  /** Show the session for `info` and connect to it. */
  function enter(info: StreamInfo) {
    appid = rowKey(info);
    preset = info.preset;
    codec = info.codec;
    running = info;
    play = null;
    follow++;
    page = 'session';
    return session.connect(info);
  }

  async function start() {
    starting = true;
    try {
      const info = await startGame(undefined, toast); // the Desktop: no saved quality
      if (destroyed) return; // left the page during the POST: the session is closed anyway
      await enter(info);
    } catch (e) {
      toastError('start the stream', e);
    } finally {
      starting = false;
    }
  }

  async function quality(r: StreamReq) {
    doing = `Switching to ${r.preset && r.preset !== 'custom' ? PRESET_NAME[r.preset] : 'custom quality'}…`;
    const liveCodec = codec;
    await session.changeQuality(withDisplay(r, matchedSize())); // a chip follows Match my display too
    preset = session.info?.preset ?? r.preset;
    codec = session.info?.codec ?? codec;
    running = session.info ?? null;
    // Remembered per game, automatically; the Desktop (no appid) and a failed switch save nothing.
    if (appid !== null && get(phase) !== 'failed') saver.save(appid, savedBody(r, liveCodec));
  }

  const dsGame = $derived(findGame($games?.games ?? [], appid)?.emulator === 'melonds');
  const gameName = $derived(findGame($games?.games ?? [], appid)?.name ?? 'this game');
  const savedFor = $derived(appid !== null && pick($prefs, findGame($games?.games ?? [], appid) ?? appid) ? gameName : null);

  const gameOrNull = () => (appid === null ? null : (findGame($games?.games ?? [], appid)?.name ?? `app-${appid}`));

  // One capture at a time: a second press while one is saving says so (the replay clip does the same).
  let shooting = false;
  async function shot() {
    const c = $canvasEl;
    if (!c?.width || !$picture) return toast('Nothing on screen yet');
    if (shooting) return toast('Still saving the last screenshot…');
    shooting = true;
    try {
      const name = fileName(gameOrNull(), 'png');
      const { png, copied } = screenshot(c);
      // Our own clipboard write is not a laptop copy: ClipSync must not send it to the host.
      void clip.adopt(copied.then((ok) => (ok ? png.then((blob) => ({ kind: 'image' as const, blob })) : null)));
      const blob = await png;
      download(blob, name); // not waiting for the clipboard
      const text = `Saved ${name}${(await copied) ? ' · copied' : ''}`;
      const g = findGame($games?.games ?? [], appid);
      if (!g || !storesShots(g)) return toast(text);
      const kept = await keepShot(blob, (b) => api.postShot(gameKey(g), b));
      if (!kept.ok) return toast(`${text}. Not kept with the game: ${kept.why}`, { error: true });
      const thumb = URL.createObjectURL(blob);
      setTimeout(() => URL.revokeObjectURL(thumb), 6000);
      toast(`${text} · kept with ${g.name}`, { thumb, ms: 5000 });
    } catch (e) {
      const m = (e as Error | null)?.name === 'SecurityError' ? 'the browser will not let this page read the video frame' : errMsg(e);
      toast(`Could not take the screenshot: ${m}`, { error: true });
    } finally {
      shooting = false;
    }
  }

  let saving = false;
  async function saveReplay() {
    if (!$settings.replaySeconds) return toast('Replay buffer is off: turn it on in Settings');
    if (saving) return toast('Already saving a clip…');
    const c = $canvasEl;
    const snap = session.replay();
    if (!snap || !c?.width) return toast('Nothing to save yet');
    saving = true;
    const name = fileName(gameOrNull(), 'mp4');
    try {
      const { blob, seconds } = await clipInWorker(snap, c.width, c.height);
      download(blob, name);
      toast(`Saved ${name} · ${Math.round(seconds)} s · ${(blob.size / 1e6).toFixed(1)} MB`, { ms: 5000 });
    } catch (e) {
      const m = errMsg(e);
      toast(m === 'nothing to save yet' ? 'Nothing to save yet' : `Could not save the clip: ${m}`, { error: m !== 'nothing to save yet' });
    } finally {
      saving = false;
    }
  }

  async function forget() {
    if (appid === null) return;
    try {
      await forgetPrefs(appid);
      toast(`Forgot the saved quality for ${gameName}`);
    } catch (e) {
      toastError('forget it', e);
    }
  }

  // Follow the game on a stream without Big Picture. hostd ends that stream itself a moment after the game.
  let left = false;
  function onPlay(p: PlayInfo) {
    play = p;
    if (left || switching || p.game?.phase !== 'ended') return;
    left = true;
    session.disconnect(); // before hostd stops the stream, so this is no lost connection
    series.close();
    toast(`${p.game.name} closed`);
    void navigate('/library');
  }
  $effect(() => {
    const mine = follow;
    if (page !== 'session') return;
    let on = true;
    void followPlay(api.play, onPlay, () => on && mine === follow);
    return () => void (on = false);
  });
  async function view(show: 'steam' | 'game') {
    try {
      play = await api.showView(show);
    } catch (e) {
      toastError(show === 'steam' ? 'show Steam' : 'go back to the game', e);
    }
  }

  // The menu (Ctrl+Alt+B). Opening it gives the mouse back; closing it takes the mouse again if the stream had it.
  let wasCaptured = false;
  let recapture = false;
  function openMenu(pad = false) {
    if (page !== 'session' || switching || leaving || $askingQuit) return;
    menuPad = pad;
    wasCaptured = captured;
    recapture = false;
    keysOpen = false;
    if (document.pointerLockElement) document.exitPointerLock();
    $canvasEl?.blur(); // input.ts lets go of every held key
    menuOpen = true;
    void refreshGames(); // what runs may have changed since the page opened
  }
  // Esc is no gesture for Chrome: outside fullscreen it could not lock the keys again, so the next click does it.
  const menuBack = (esc: boolean) => void (recapture = wasCaptured && (!esc || kbLocked));
  function menuClosed() {
    if (recapture && !document.pointerLockElement) $canvasEl?.click();
    recapture = false;
  }
  function toggleMenu(pad = false) {
    if (!menuOpen) return openMenu(pad);
    menuBack(false);
    menuOpen = false;
  }

  /** The on-screen keys, from the controller. Over the open menu it closes that instead. */
  function toggleKeys() {
    if (menuOpen) return toggleMenu();
    keysOpen = !keysOpen;
    if (keysOpen && document.pointerLockElement) document.exitPointerLock();
  }

  /** Quit what runs, then stream `g` on this page. */
  async function playNext(g: Game, quit: Game[]) {
    if (switching) return;
    try {
      if (quit.length) {
        switching = `Closing ${quit.map((x) => x.name).join(', ')}…`;
        const left = await quitAll(quit, (k) => api.quit(k));
        void refreshGames();
        if (left) {
          const action = { label: 'Force quit', run: () => askQuit(left, true) };
          return toast(`${left.name} is still running, so ${g.name} was not started`, { ms: 30_000, action });
        }
      }
      if (destroyed) return;
      switching = `Starting ${g.name}…`;
      const info = await session.switchTo(() => startGame(g, toast));
      if (info && !destroyed) void enter(info);
    } catch (e) {
      toastError(`start ${g.name}`, e);
      if (!destroyed && $phase === 'connecting') void boot(); // the old stream is gone: show what the host has now
    } finally {
      switching = null;
    }
  }

  async function disconnect() {
    if (leaving) return;
    leaving = left = true;
    session.disconnect();
    series.close();
    try {
      await api.stopStream();
    } catch {}
    toast('Stream stopped');
    await navigate('/library');
  }

  function capture() {
    const c = $canvasEl;
    if (!c) return;
    if (captured) {
      document.exitPointerLock();
      c.blur();
    } else c.click(); // input.ts: the click focuses the canvas and asks for Pointer Lock
  }

  const hotkeys = (win: Window) =>
    reserveHotkeys(win, () => page === 'session', (k) => {
      if (k === 'menu') {
        window.focus(); // the menu is in this window
        toggleMenu();
      } else void (k === 'shot' ? shot() : saveReplay());
    });

  // Said once per page load: a lock that failed, so the user knows why Esc frees the mouse.
  let lockWarned = false;
  /** Fullscreen with Keyboard Lock. Inside a click only (Chrome wants a gesture for fullscreen). */
  async function goFull(fromButton: boolean) {
    const r = await enterPlay(pageEnv());
    kbLocked = r.locked;
    if (r.locked) {
      // The first time (per browser) a capture locks the keys, say how to get the mouse back.
      if (fromButton) toast('Fullscreen: Esc goes to the game. Hold Esc to release the mouse');
      else if (!seen(HINT_KEY)) toast('Hold Esc to release the mouse. A tap on Esc goes to the game', { ms: 6000 });
      return;
    }
    if (!fromButton && lockWarned) return;
    lockWarned = true;
    toast(`Esc lock is off (${r.why}): a tap on Esc frees the mouse. Send Esc from the top bar instead`, { error: fromButton });
  }

  function fullscreen() {
    if (document.fullscreenElement) return void document.exitFullscreen().catch(() => {});
    void goFull(true);
  }

  // The controller's extra buttons (Settings > Controller). They are the page's: gamepad.ts never sees them, so the game
  // does not either. Each press comes once, and only counts while one of Brisk's windows has the focus.
  const fromPad: Record<ExtraAction, () => void> = {
    none: () => {},
    menu: () => (window.focus(), toggleMenu(true)),
    keys: toggleKeys,
    stats: () => void (statsOn = !statsOn),
    shot: () => void shot(),
    replay: () => void saveReplay(),
    mute: () => ((muted = !muted), toast(muted ? 'Sound off' : 'Sound on')),
    mic: async () => {
      const was = get(micOn);
      await session.toggleMic();
      if (get(micOn) !== was) toast(was ? 'Mic off' : 'Mic on: the host hears you');
    },
    fullscreen: () => {
      // Chrome does not count a controller as a click, so going in works only just after a real one.
      if (document.fullscreenElement || navigator.userActivation?.isActive) return fullscreen();
      toast('Chrome wants a click or a key before fullscreen. Click the picture once');
    },
  };
  function extraPress(e: Extra) {
    if (page !== 'session' || switching || leaving || $askingQuit || !second.focused(document)) return;
    fromPad[get(settings).padActions[e]]();
  }
  const extrasOn = $derived($settings.padExtras);
  const extras = padExtras.state;
  $effect(() => {
    if (extrasOn && extrasSupported()) return padExtras.start(extraPress);
  });

  const clipboardSync = $derived($settings.clipboardSync);
  $effect(() => {
    if ($phase !== 'live' || !clipboardSync) return;
    clip.start();
    return () => clip.stop();
  });

  // Screen wake lock while live (Settings > Streaming); released on failed, disconnect and unmount.
  let awake: ReturnType<typeof keepAwake> | null = null; // made in the browser only (effects never run on the server)
  const keepAwakeOn = $derived($settings.keepAwake);
  $effect(() => {
    const on = $phase === 'live' && keepAwakeOn;
    (awake ??= keepAwake()).set(on);
  });

  // Mount the session's canvas (a fresh one per connection) into the stage.
  $effect(() => {
    const c = $canvasEl;
    if (!c || !stage || c.parentElement === stage) return;
    // The last picture stays on top until the new connection has one. The keys and the mouse go over at once, while the
    // canvas that has them is still in the page: taking it out would let go of both.
    const old = [...stage.children] as HTMLElement[];
    stage.prepend(c);
    if (old.includes(document.activeElement as HTMLElement)) c.focus();
    // From one element to another Chrome needs no click for the lock.
    if (old.includes(document.pointerLockElement as HTMLElement)) Promise.resolve(c.requestPointerLock()).catch(() => {});
    for (const e of old) e.removeAttribute('id');
    for (const e of old.slice(0, -1)) e.remove(); // connections that never had a picture
  });
  $effect(() => {
    if ($picture) for (const e of [...stage.children]) if (e !== $canvasEl) e.remove();
  });

  onMount(() => {
    const esc = holdEsc();
    let raf = 0;
    const tick = () => {
      hold = esc.tick(performance.now());
      if (hold.fired) {
        document.exitPointerLock(); // input.ts releases keys on the lock change
        $canvasEl?.blur();
        hold = esc.release(performance.now());
        return;
      }
      raf = requestAnimationFrame(tick); // only while Esc is held
    };
    const down = (e: KeyboardEvent) => {
      if (e.code !== 'Escape' || !kbLocked || !document.pointerLockElement) return;
      const first = !e.repeat && hold.progress === 0;
      hold = esc.press(performance.now());
      if (first) raf = requestAnimationFrame(tick);
    };
    const up = (e: KeyboardEvent) => {
      if (e.code !== 'Escape') return;
      cancelAnimationFrame(raf);
      hold = esc.release(performance.now());
    };
    // Reserved hotkeys (the popped-out window gets the same: see hotkeys), in the capture phase so input.ts (window, bubble phase) never sees them.
    const unhot = hotkeys(window);
    const cap = () => {
      locked = !!document.pointerLockElement;
      captured = locked || document.activeElement?.id === 'video';
    };
    // A click that captures the stream also goes fullscreen with the keys locked (the click is the
    // gesture Chrome wants). Capture phase: before input.ts asks for Pointer Lock on the same click.
    const captureClick = (e: MouseEvent) => {
      if ((e.target as Element | null)?.id !== 'video' || document.pointerLockElement || page !== 'session' || popped) return;
      if (document.fullscreenElement && kbLocked) return;
      void goFull(false);
    };
    const fs = () => {
      if (!document.fullscreenElement) kbLocked = false;
    };
    // Controller: Back + Start held opens or closes the on-screen keys (and frees the mouse for them).
    const chord = padChord();
    const padTimer = setInterval(() => {
      if (page !== 'session' || !$pads.length || !document.hasFocus()) return;
      const t = performance.now();
      const fired = (navigator.getGamepads?.() ?? []).map((p) => chord(p, t)).some(Boolean); // every pad, each its own hold
      if (fired && !leaving) toggleKeys();
    }, 50);
    const clipFocus = () => void clip.focus();
    // Drag and drop of files from the laptop (needs a free pointer: not while it is locked).
    const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
    // dragenter/dragleave fire per element crossed: count them, the overlay shows while > 0.
    let depth = 0;
    const dragIn = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      dropping = ++depth > 0;
    };
    const over = (e: DragEvent) => {
      if (hasFiles(e)) e.preventDefault(); // else Chrome opens the file
    };
    const leave = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth = Math.max(0, depth - 1);
      dropping = depth > 0;
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth = 0;
      dropping = false;
      uploads.add(Array.from(e.dataTransfer!.files));
    };
    // Every listener below goes when the page unmounts.
    const gone = new AbortController();
    const on = listener(gone.signal);
    on(window, 'dragenter', dragIn);
    on(window, 'dragover', over);
    on(window, 'dragleave', leave);
    on(window, 'drop', drop);
    on(window, 'focus', clipFocus);
    on(document, 'visibilitychange', clipFocus);
    on(document, 'pointerlockchange', clipFocus);
    on(document, 'click', captureClick, { capture: true });
    on(window, 'keydown', down);
    on(window, 'keyup', up);
    on(document, 'pointerlockchange', cap);
    on(document, 'focusin', cap);
    let outT: ReturnType<typeof setTimeout> | undefined;
    on(document, 'focusout', () => (clearTimeout(outT), (outT = setTimeout(cap))));
    on(document, 'fullscreenchange', fs);
    const off = onCommand((c) => {
      if (c.type === 'stats') statsOn = !statsOn;
      else if (page === 'session' && c.preset !== preset) void quality({ preset: c.preset });
    });
    void boot();
    const flushOnHide = () => (saver.flush(), series.close());
    on(window, 'pagehide', flushOnHide); // closing the tab never runs the cleanup below
    const unwatchPrefs = watchPrefs();
    const unwatchGames = watchGames(); // the game's name for "Saved for …"
    return () => {
      gone.abort();
      clearTimeout(outT);
      unwatchPrefs();
      unwatchGames();
      // Leaving /stream (the island unmounts on navigation): release keys, close everything.
      destroyed = true;
      saver.flush(); // a change made in the last second still counts
      session.disconnect();
      series.close();
      clip.stop();
      awake?.stop();
      uploads.cancel();
      off();
      cancelAnimationFrame(raf);
      clearInterval(padTimer);
      unhot();
      releaseKeys(pageEnv());
      if (document.pointerLockElement) document.exitPointerLock();
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    };
  });
</script>

<div class="stream" data-state={page === 'session' ? $phase : page}>
  <div class="stage" class:old={!$picture} class:cut={dsShown} style={dsShown} bind:this={stage}></div>

  {#if page === 'session'}
    <GhostBar
      host={$host?.name ?? 'host'}
      rttMs={$stats.rttMs}
      {preset}
      {codec}
      {captured}
      {clipDenied}
      {upload}
      pads={$pads}
      battery={$extras.battery}
      padNote={$extras.link === 'absent' || $extras.link === 'blocked' ? 'Extra buttons are not connected (Settings, Controller)' : null}
      onfiles={(f) => uploads.add(f)}
      bind:statsOn
      onvolume={(v) => session.setVolume(v)}
      micOn={$micOn}
      onmic={() => session.toggleMic()}
      oncapture={capture}
      onquality={quality}
      {savedFor}
      onforget={forget}
      onfullscreen={fullscreen}
      ondisconnect={disconnect}
      replaySeconds={$settings.replaySeconds}
      onshot={shot}
      storesShots={storesShots(findGame($games?.games ?? [], appid) ?? { appid: 0 })}
      onreplay={saveReplay}
      live={running}
      onkey={(code, down, mods) => void session.key(code, down, mods)}
      bind:keysOpen
      bind:vol
      bind:muted
      onmenu={(pad) => openMenu(pad)}
      steamShown={play?.live ? play.steamShown : null}
      onview={view}
      popped={dsGame && $phase !== 'failed' ? popped : null}
      onpop={() => ds?.toggle()}
    />
    {#if dsGame && $phase !== 'failed'}
      <DsPopout bind:this={ds} {second} {hotkeys} canvas={$canvasEl} hostSize={running?.hostSize} game={gameName} bind:popped bind:shown={dsShown} />
    {/if}
    <StreamMenu
      bind:open={menuOpen}
      pad={menuPad}
      games={$games?.games ?? null}
      failed={$gamesFailed}
      streamed={appid}
      stuck={$stuck}
      bind:vol
      bind:muted
      micOn={$micOn}
      steamShown={play?.live ? play.steamShown : null}
      needs={steamNeeds(play)}
      onplay={playNext}
      onquit={(g, force) => askQuit(g, force, menuPad)}
      onview={view}
      onmic={() => session.toggleMic()}
      onshot={shot}
      onstop={disconnect}
      onback={menuBack}
      onclosed={menuClosed}
    />
    {#if statsOn}<StatsCard stats={$stats} path={$host?.path === 'relay' ? 'Relay' : $host?.path === 'direct' ? 'Direct' : null} />{/if}
    {#if $phase === 'live' && $picture && !switching}<LaunchNotice info={play} {locked} pad={$pads.length > 0} onview={view} onstop={disconnect} />{/if}
    {#if switching || leaving}
      <!-- the pill below says it -->
    {:else if play?.error}
      <div class="center glass card" role="alert" {@attach padNav()}>
        <h3>The stream could not start</h3>
        <p class="muted">{play.error}.</p>
        <div class="row"><a class="btn" href="/settings#streaming">Settings</a><a class="btn ghost" href="/library">Library</a></div>
      </div>
    {:else if $phase === 'failed'}
      <div class="center glass card" role="alert" {@attach padNav({ also: NOTE })}>
        <h3>Lost the connection</h3>
        <p class="muted">The stream stopped answering. It may still be running on the host.</p>
        <div class="row"><button class="btn" onclick={boot}>Reconnect</button><a class="btn ghost" href="/library">Library</a></div>
      </div>
    {/if}
    {#if $needsSound}
      <button class="sound glass" onclick={() => session.resumeSound()}><span class="ic-s"></span> Tap or press a key for sound</button>
    {/if}
    {#if hold.progress > 0}
      <div class="esc glass" role="status">
        <div class="ring" style="--p:{hold.progress * 100}"><b>{((1 - hold.progress) * 0.8).toFixed(1)}</b></div>
        <div><b>Hold Esc</b> to give your mouse back<div class="muted small">Release in {((1 - hold.progress) * 0.8).toFixed(1)} s</div></div>
      </div>
    {/if}
  {:else if page === 'idle'}
    <div class="bg" aria-hidden="true"><Smoke idle accent={ACCENT_HEX[$settings.accent]} /></div>
    <div class="center glass card" {@attach padNav({ also: NOTE })}>
      <h3>Nothing is streaming</h3>
      {#if play?.error}<p class="why" role="alert">The last stream could not start: {play.error}.</p>{/if}
      <p class="muted">Start the desktop of {$host?.name ?? 'your host'}, or pick a game in the Library.</p>
      <div class="row">
        <button class="btn" disabled={starting} onclick={start}>{starting ? 'Starting…' : 'Start'}</button>
        <a class="btn ghost" href="/library">Library</a>
      </div>
    </div>
  {:else if page === 'unsupported'}
    <div class="center glass card">
      <h3>This browser can't stream</h3>
      <p class="muted">Brisk needs WebTransport and WebCodecs: use a current Chrome or Firefox (desktop) on http://localhost.</p>
    </div>
  {/if}
  <!-- Always here, so a screen reader hears each change. -->
  <div class="wait" role="status">
    {#if waiting && late < 2}
      <div class="center glass pill"><span class="spin"></span> {waiting}{#if late && page === 'session'}<button class="btn ghost sm" onclick={disconnect}>Stop stream</button>{/if}</div>
    {/if}
  </div>
  {#if waiting && late === 2 && !menuOpen && !keysOpen}
    <div class="center glass card" role="alert" {@attach padNav()}>
      {#if page === 'session'}
        <h3>Still no picture</h3>
        <p class="muted">Nothing has come from {$host?.name ?? 'the host'} for a while. Brisk keeps waiting for it.</p>
        <div class="row"><button class="btn" onclick={boot}>Try again</button><button class="btn ghost" onclick={disconnect}>Stop stream</button></div>
      {:else}
        <h3>No answer yet</h3>
        <p class="muted">{$host?.name ?? 'The host'} may be off, or this device is not on the tailnet. Brisk keeps trying.</p>
        <div class="row"><a class="btn" href="/library">Library</a></div>
      {/if}
    </div>
  {/if}
  {#if dropping}
    <div class="drop" aria-hidden="true"><div class="glass card"><h3>Drop to send to {$host?.name ?? 'host'}</h3><p class="muted">Saved in ~/Downloads/brisk</p></div></div>
  {/if}
  {#if upload}
    <div class="up glass mono" role="status">Sending {upload.u.name} · {pct(upload.u)}%{upload.queued ? ` · ${upload.queued} more` : ''}</div>
  {/if}
</div>

<style>
  /* Covers the shell (sidebar included): the stream is the whole window. */
  .stream { position: fixed; inset: 0; z-index: 30; background: #000; }
  .stage { position: absolute; inset: 0; display: grid; }
  .bg { position: absolute; inset: 0; overflow: hidden; pointer-events: none; opacity: .5; }
  .stage :global(canvas) { width: 100%; height: 100%; object-fit: contain; outline: none; display: block; grid-area: 1 / 1; min-width: 0; min-height: 0; }
  /* No new pictures (connecting, a drop, stopping): the last one stays, dimmed so nobody takes it for the game. */
  .stage.old :global(canvas) { opacity: .45; }
  .stage :global(canvas:not(#video)) { pointer-events: none; }
  /* One DS screen is in its own window: the canvas is moved and clipped so that only the other one shows, as large as fits.
     --fw/--fh: the frame; --x/--y/--w/--h: the part to show (all in frame pixels). */
  .stage.cut { container-type: size; }
  .stage.cut :global(canvas) {
    --k: min(100cqw / var(--w), 100cqh / var(--h));
    position: absolute; object-fit: fill; touch-action: none;
    width: calc(var(--fw) * var(--k)); height: calc(var(--fh) * var(--k));
    left: calc((100cqw - var(--w) * var(--k)) / 2 - var(--x) * var(--k));
    top: calc((100cqh - var(--h) * var(--k)) / 2 - var(--y) * var(--k));
    clip-path: inset(calc(var(--y) * var(--k)) calc((var(--fw) - var(--x) - var(--w)) * var(--k)) calc((var(--fh) - var(--y) - var(--h)) * var(--k)) calc(var(--x) * var(--k)));
  }
  .center { position: absolute; inset: 0; margin: auto; width: fit-content; height: fit-content; } /* not by transform: a style's .card:hover sets its own */
  .pill { display: flex; gap: 10px; align-items: center; padding: 10px 18px; border-radius: 999px; font-weight: 500; }
  .sm { padding: 4px 12px; font-size: 13px; }
  .card { padding: 22px 24px; width: min(420px, calc(100vw - 32px)); display: grid; gap: 10px; border-radius: var(--r-card); }
  .card:hover { transform: none !important; rotate: none !important; } /* the styles lift Home's cards; this one holds still under the pointer */
  .card p { margin: 0; }
  .why { color: var(--warn); }
  .row { display: flex; gap: 10px; margin-top: 6px; }
  .spin { width: 14px; height: 14px; border-radius: 50%; border: 2px solid color-mix(in srgb, #fff 25%, transparent); border-top-color: var(--accent); animation: sp .8s linear infinite; }
  @keyframes sp { to { transform: rotate(360deg); } }
  .sound { white-space: nowrap; position: absolute; left: 50%; bottom: 70px; transform: translateX(-50%); padding: 10px 18px; border-radius: 999px; font-weight: 600; cursor: pointer; display: flex; gap: 8px; align-items: center; }
  .ic-s { width: 8px; height: 8px; border-radius: 50%; background: var(--warn); }
  .esc { position: absolute; left: 50%; top: 40%; transform: translate(-50%, -50%); padding: 12px 18px; border-radius: 18px; display: flex; gap: 12px; align-items: center; z-index: 36; }
  .ring { width: 34px; height: 34px; border-radius: 50%; background: conic-gradient(var(--accent) calc(var(--p, 0) * 1%), color-mix(in srgb, #fff 14%, transparent) 0); display: grid; place-items: center; }
  .ring b { width: 26px; height: 26px; border-radius: 50%; background: #12151b; display: grid; place-items: center; font-size: 10.5px; font-family: var(--mono); }
  .small { font-size: 12px; }
  .drop { position: absolute; inset: 12px; z-index: 40; border: 2px dashed var(--accent); border-radius: 22px; display: grid; place-items: center; background: #0008; pointer-events: none; }
  .drop .card { text-align: center; }
  .up { position: absolute; right: 16px; bottom: 16px; padding: 8px 14px; border-radius: 999px; font-size: 12px; z-index: 36; max-width: 60vw; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
