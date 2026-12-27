// The page's second window (a popped-out DS screen) as input sees it. Framework-free.
//
// The two windows share one input stream, so what counts is whether either of them has the focus. A click from one
// to the other leaves neither focused for a moment (the old window's `blur` comes first), hence the grace.
// The second window also lends its timers: the browser slows the main page's while it is fully covered.

/// A place on the host's screen, 0..=ABS_MAX (input.ts) on each axis.
export type Point = { x: number; y: number };

export const FOCUS_GRACE_MS = 100;

/// What input needs of the second window (a real Window, or a plain object in tests).
export interface SecondWin extends EventTarget {
  document: { hasFocus(): boolean; activeElement: unknown };
  navigator: { getGamepads(): readonly (Gamepad | null)[] };
  setTimeout(f: () => void, ms: number): unknown;
  setInterval(f: () => void, ms: number): number;
  clearInterval(id: number): void;
}

export interface Second {
  win: SecondWin;
  /// Its picture: takes the keys and the stylus.
  canvas: EventTarget & { blur(): void };
  /// Where a pointer event on that window's picture lands on the host; null off the touch screen (never when `clamp`).
  at(where: 'main' | 'second', e: PointerEvent, clamp: boolean): Point | null;
}

type MainDoc = { hasFocus(): boolean; visibilityState: string };

/// The second window while there is one. The page opens and closes it; each connection's input follows.
export class SecondWindow {
  now: Second | null = null;
  private gone: AbortController | null = null;
  private subs = new Set<() => void>();

  open(s: Second) {
    this.close();
    this.now = s;
    this.gone = new AbortController();
    for (const f of this.subs) f();
  }

  close() {
    this.now = null;
    this.gone?.abort();
    this.gone = null;
  }

  /// Runs `f` for the window open now and for each one opened later, until `until` aborts. `gone` aborts when that
  /// window closes or `until` does.
  each(until: AbortSignal, f: (s: Second, gone: AbortSignal) => void) {
    const run = () => this.now && this.gone && f(this.now, AbortSignal.any([until, this.gone.signal]));
    this.subs.add(run);
    until.addEventListener('abort', () => this.subs.delete(run), { once: true });
    run();
  }

  /// Either window has the focus.
  focused(doc: MainDoc): boolean {
    return (doc.hasFocus() && doc.visibilityState === 'visible') || !!this.now?.win.document.hasFocus();
  }

  /// The pads as the focused window sees them (the other one's list goes stale). A window lists none until a button is
  /// pressed in it, so the other window's list stands in: an empty one would unplug the pad on the host.
  pads(main: { getGamepads(): readonly (Gamepad | null)[] }): readonly (Gamepad | null)[] {
    if (!this.now) return main.getGamepads();
    const { win } = this.now;
    const order = win.document.hasFocus() ? [win.navigator, main] : [main, win.navigator];
    for (const n of order) {
      const l = n.getGamepads();
      if (Array.from(l).some((g) => g?.connected)) return l;
    }
    return [];
  }
}
