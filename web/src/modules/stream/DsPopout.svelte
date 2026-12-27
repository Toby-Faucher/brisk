<script lang="ts">
  // One DS screen in a window of its own (docs/ui-notes.md, "Pop out a DS screen"). There is one stream and one decoder,
  // here in the main window: each decoded frame is drawn whole on the main canvas and its cut-out part on the other
  // window's canvas. Unmounting (another game, a failed or stopped stream, leaving the page) closes that window.
  import { flushSync, mount, onDestroy, onMount, unmount } from 'svelte';
  import { api, type DsLayout } from '../../state/api';
  import type { Second, SecondWindow } from '../../lib/second';
  import { toast } from '../../shell/Toasts.svelte';
  import { DEFAULT_LAYOUT, canCut, cut, loadPop, menuBar, picture as contentOf, savePop, toHost, turnMore, type Rect } from './ds';
  import PopView from './PopView.svelte';

  let {
    second,
    canvas,
    hostSize,
    game,
    hotkeys,
    popped = $bindable(false),
    shown = $bindable(null),
  }: {
    second: SecondWindow;
    /** The main window's canvas, which holds the whole picture. */
    canvas: HTMLCanvasElement | null;
    hostSize?: readonly [number, number] | null;
    game: string;
    /** Brisk's own shortcuts on the other window too; returns the way to take them off. */
    hotkeys: (win: Window) => () => void;
    popped?: boolean;
    /** CSS variables for the main window's part of the picture (Stream.svelte `.cut`), null while nothing is popped out. */
    shown?: string | null;
  } = $props();

  type View = { draw(src: CanvasImageSource): void; picture(): HTMLCanvasElement };
  let layout = $state<DsLayout>(DEFAULT_LAYOUT);
  let prefs = $state(loadPop());
  let frame = $state<[number, number]>([0, 0]);
  let menu = $state(0); // melonDS's menu bar, in frame pixels
  let win: Window | null = null;
  let view: View | null = null;
  let gone = new AbortController();

  const content = $derived(contentOf(frame[0], frame[1], hostSize));
  const panel = $derived<Rect>({ ...content, y: content.y + menu, h: content.h - menu });
  const screens = $derived(frame[0] ? cut(layout, panel, hostSize ? hostSize[0] / content.w : 1) : null);
  const main = $derived(screens?.[prefs.screen === 'top' ? 'bottom' : 'top']);
  $effect(() => {
    shown =
      popped && main ? `--fw:${frame[0]};--fh:${frame[1]};--x:${main.x};--y:${main.y};--w:${main.w};--h:${main.h}` : null;
  });

  onMount(() => {
    api.dsScreens().then(
      (l) => (layout = l),
      () => {}, // an old hostd: melonDS's defaults
    );
    window.addEventListener('pagehide', close); // closing or reloading the main window
    return () => window.removeEventListener('pagehide', close);
  });
  onDestroy(close);

  /** The frame's size, and the menu bar from a strip of the picture's right edge. Reads pixels back: not for every frame. */
  function measure(src: CanvasImageSource, w: number, h: number) {
    frame = [w, h];
    const rows = Math.max(4, Math.round(content.h / 10));
    const c = document.createElement('canvas');
    [c.width, c.height] = [1, rows];
    const ctx = c.getContext('2d', { willReadFrequently: true })!;
    ctx.drawImage(src, Math.floor(content.x + content.w) - 3, Math.ceil(content.y), 1, rows, 0, 0, 1, rows);
    menu = menuBar(ctx.getImageData(0, 0, 1, rows).data);
  }
  const look = () => canvas?.width && measure(canvas, canvas.width, canvas.height);

  /** Every decoded frame (lib/video.ts); nothing to do while no screen is popped out. */
  export function picture(f: VideoFrame) {
    if (!view) return;
    if (f.displayWidth !== frame[0] || f.displayHeight !== frame[1]) measure(f, f.displayWidth, f.displayHeight);
    view.draw(f);
  }

  const at: Second['at'] = (where, e, clamp) => {
    const here = where === 'second' ? prefs.screen : prefs.screen === 'top' ? 'bottom' : 'top';
    if (!screens || !view || !canvas || here !== 'bottom') return null;
    const p = [e.clientX, e.clientY] as const;
    if (where === 'second') return toHost(p, view.picture().getBoundingClientRect(), screens.bottom, prefs.turn, screens.bottom, frame, clamp);
    const all = { x: 0, y: 0, w: frame[0], h: frame[1] };
    return toHost(p, canvas.getBoundingClientRect(), all, 0, screens.bottom, frame, clamp);
  };

  /** Pop the remembered screen out, or put it back. In a click: the browser opens a window only for one. */
  export function toggle() {
    if (win) return close();
    if (!canCut(layout)) {
      return toast('melonDS shows the screens in a way Brisk cannot split. In melonDS, set View > Screen sizing to Even and pick a layout other than Hybrid', { ms: 8000 });
    }
    const place = prefs.left === undefined || prefs.top === undefined ? '' : `,left=${prefs.left},top=${prefs.top}`;
    const w = window.open('', 'brisk-ds-screen', `popup,width=${prefs.width},height=${prefs.height}${place}`);
    if (!w) return toast('The browser blocked the window. Allow pop-ups for this page and try again', { error: true });
    win = w;
    dress(w.document);
    if (document.pointerLockElement) document.exitPointerLock();
    look();
    view = mount(PopView, {
      target: w.document.body,
      props: {
        win: w,
        get screen() {
          return prefs.screen;
        },
        get turn() {
          return prefs.turn;
        },
        get part() {
          return screens?.[prefs.screen] ?? null;
        },
        onswap: () => {
          prefs.screen = prefs.screen === 'top' ? 'bottom' : 'top';
          keep();
          name();
        },
        onturn: () => {
          prefs.turn = turnMore(prefs.turn);
          // A quarter turn stands the picture up or lays it down: the window follows.
          const [iw, ih] = [w.innerWidth, w.innerHeight];
          if (!w.document.fullscreenElement) w.resizeBy(ih - iw, iw - ih);
          keep();
        },
        onback: close,
      },
    }) as View;
    flushSync(); // its canvas is bound now, not a tick later
    popped = true;
    gone = new AbortController();
    const { signal } = gone;
    w.addEventListener('pagehide', close, { signal });
    w.addEventListener('resize', keep, { signal });
    // The menu bar comes and goes with melonDS's own fullscreen: look again whenever a window gets the focus.
    w.addEventListener('focus', look, { signal });
    window.addEventListener('focus', look, { signal });
    signal.addEventListener('abort', hotkeys(w));
    // Match my computer can change the mode while the window is open.
    const mode = new MutationObserver(() => w.document.documentElement.setAttribute('data-mode', document.documentElement.dataset.mode ?? 'light'));
    mode.observe(document.documentElement, { attributeFilter: ['data-mode'] });
    signal.addEventListener('abort', () => mode.disconnect());
    second.open({ win: w as unknown as Second['win'], canvas: view.picture(), at });
    name();
    if (canvas?.width) view.draw(canvas);
    w.focus();
    view.picture().focus();
  }

  const name = () => win && (win.document.title = `${prefs.screen === 'top' ? 'Top' : 'Bottom'} screen · ${game}`);

  /** An empty document gets this page's theme and styles, as text: a linked sheet would load after the window shows. */
  function dress(doc: Document) {
    for (const a of document.documentElement.attributes) doc.documentElement.setAttribute(a.name, a.value);
    const style = doc.createElement('style');
    style.textContent = Array.from(document.styleSheets, (s) => Array.from(s.cssRules, (r) => r.cssText).join('\n')).join('\n');
    doc.head.replaceChildren(style);
    doc.body.replaceChildren();
  }

  /** Remember the window as it is now (a fullscreen one keeps the size it had before). */
  function keep() {
    if (win && !win.closed && !win.document.fullscreenElement && win.innerWidth && win.innerHeight)
      Object.assign(prefs, { width: win.innerWidth, height: win.innerHeight, left: win.screenX, top: win.screenY });
    savePop(prefs);
  }

  function close() {
    if (!win) return;
    const w = win;
    keep();
    win = null;
    gone.abort();
    second.close(); // lets go of everything held
    if (view) void unmount(view);
    view = null;
    popped = false;
    w.close();
  }
</script>
