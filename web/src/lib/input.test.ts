import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ABS_MAX,
  attach,
  buttonFrame,
  CODE_TO_VK,
  FLUSH_MS,
  HEARTBEAT_MS,
  heartbeatFrame,
  InputSender,
  keyFrame,
  KIND_BUTTON,
  KIND_KEY,
  KIND_MOVE,
  KIND_POINT,
  KIND_SCROLL,
  modifiers,
  moveFrame,
  pointFrame,
  scrollFrame,
  sendCode,
  wheelUnits,
} from './input';
import { FOCUS_GRACE_MS, SecondWindow } from './second';

const range = (p: string, n: number, from = 0) => Array.from({ length: n }, (_, i) => `${p}${i + from}`);
const letters = Array.from({ length: 26 }, (_, i) => `Key${String.fromCharCode(65 + i)}`);
const REQUIRED = [
  ...letters,
  ...range('Digit', 10),
  ...range('F', 12, 1),
  ...range('Numpad', 10),
  'ArrowLeft',
  'ArrowUp',
  'ArrowRight',
  'ArrowDown',
  'ShiftLeft',
  'ShiftRight',
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'MetaLeft',
  'MetaRight',
  'Enter',
  'Escape',
  'Backspace',
  'Tab',
  'Space',
  'CapsLock',
  'Insert',
  'Delete',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'NumpadMultiply',
  'NumpadAdd',
  'NumpadSubtract',
  'NumpadDecimal',
  'NumpadDivide',
  'NumpadEnter',
  'NumLock',
  'Semicolon',
  'Equal',
  'Comma',
  'Minus',
  'Period',
  'Slash',
  'Backquote',
  'BracketLeft',
  'Backslash',
  'BracketRight',
  'Quote',
];

describe('CODE_TO_VK', () => {
  it('maps spot checks to Windows virtual-key codes', () => {
    expect(CODE_TO_VK.KeyA).toBe(0x41);
    expect(CODE_TO_VK.KeyZ).toBe(0x5a);
    expect(CODE_TO_VK.Digit0).toBe(0x30);
    expect(CODE_TO_VK.F1).toBe(0x70);
    expect(CODE_TO_VK.F12).toBe(0x7b);
    expect(CODE_TO_VK.ArrowLeft).toBe(0x25);
    expect(CODE_TO_VK.ArrowDown).toBe(0x28);
    expect(CODE_TO_VK.ShiftLeft).toBe(0xa0);
    expect(CODE_TO_VK.ControlRight).toBe(0xa3);
    expect(CODE_TO_VK.MetaLeft).toBe(0x5b);
    expect(CODE_TO_VK.Numpad7).toBe(0x67);
    expect(CODE_TO_VK.NumpadDecimal).toBe(0x6e);
    expect(CODE_TO_VK.Semicolon).toBe(0xba);
    expect(CODE_TO_VK.Quote).toBe(0xde);
    expect(CODE_TO_VK.Space).toBe(0x20);
  });
  it('misses none of the keys it should have', () => {
    expect(REQUIRED.filter((c) => !(c in CODE_TO_VK))).toEqual([]);
  });
  it('gives each code its own vk (NumpadEnter is VK_RETURN, as Moonlight sends it)', () => {
    const seen = new Map<number, string>();
    const dups: string[] = [];
    for (const [code, vk] of Object.entries(CODE_TO_VK)) {
      expect(vk, code).toBeGreaterThan(0);
      expect(vk, code).toBeLessThan(0xff);
      if (seen.has(vk)) dups.push(`${seen.get(vk)}=${code}`);
      else seen.set(vk, code);
    }
    expect(dups).toEqual(['Enter=NumpadEnter']);
  });
});

describe('frames', () => {
  it('are len + kind + little-endian fields', () => {
    expect([...keyFrame(0x41, true, 1)]).toEqual([4, KIND_KEY, 0x41, 1, 1]);
    expect([...moveFrame(-5, 258)]).toEqual([5, KIND_MOVE, 0xfb, 0xff, 0x02, 0x01]);
    expect([...buttonFrame(3, false)]).toEqual([3, KIND_BUTTON, 3, 0]);
    expect([...scrollFrame(-120)]).toEqual([3, KIND_SCROLL, 0x88, 0xff]);
    expect([...heartbeatFrame]).toEqual([1, 0x14]);
  });
  it('modifier bits are shift 1, ctrl 2, alt 4, meta 8', () => {
    expect(modifiers({ shiftKey: true, ctrlKey: false, altKey: true, metaKey: false })).toBe(5);
    expect(modifiers({ shiftKey: false, ctrlKey: true, altKey: false, metaKey: true })).toBe(10);
  });
  it('wheel: one 100 px notch down is -120, lines and pages scale', () => {
    expect(wheelUnits(100, 0)).toBe(-120);
    expect(wheelUnits(-3, 1)).toBe(120);
    expect(wheelUnits(1, 2)).toBe(-120);
  });
});

function sender() {
  const out: number[][] = [];
  const s = new InputSender((f) => (out.push([...f]), true));
  return { s, out };
}

describe('InputSender', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('coalesces mouse motion into one message per flush interval', () => {
    const { s, out } = sender();
    for (let i = 0; i < 8; i++) s.move(1, -1); // a 1 kHz mouse for 8 ms
    expect(out).toEqual([]);
    vi.advanceTimersByTime(FLUSH_MS);
    expect(out).toEqual([[...moveFrame(8, -8)]]);
    vi.advanceTimersByTime(100);
    expect(out.length).toBe(1); // nothing new, nothing sent
  });

  it('sends motion before a button or key, so order is kept', () => {
    const { s, out } = sender();
    s.move(3, 0);
    s.button(1, true);
    s.move(0, 2);
    s.key(0x42, true, 0);
    expect(out).toEqual([[...moveFrame(3, 0)], [...buttonFrame(1, true)], [...moveFrame(0, 2)], [...keyFrame(0x42, true, 0)]]);
  });

  it('splits motion beyond i16', () => {
    const { s, out } = sender();
    s.move(40000, 0);
    s.flush();
    expect(out).toEqual([[...moveFrame(32767, 0)], [...moveFrame(40000 - 32767, 0)]]);
  });

  it('drops motion the writer refuses (back-pressure) without losing later releases', () => {
    const out: number[][] = [];
    let open = false;
    const s = new InputSender((f, droppable) => (droppable && !open ? false : (out.push([...f]), true)));
    s.key(0x41, true, 0);
    s.move(5, 5);
    s.flush();
    expect(s.stats.dropped).toBe(1);
    s.key(0x41, false, 0);
    expect(out).toEqual([[...keyFrame(0x41, true, 0)], [...keyFrame(0x41, false, 0)]]);
    open = true;
  });

  it('sends a heartbeat only while something is held', () => {
    const { s, out } = sender();
    const beats = () => out.filter((f) => f.length === heartbeatFrame.length && f[1] === heartbeatFrame[1]).length;
    vi.advanceTimersByTime(HEARTBEAT_MS * 4);
    expect(beats()).toBe(0); // nothing held
    s.key(0x41, true, 0);
    vi.advanceTimersByTime(HEARTBEAT_MS * 4);
    expect(beats()).toBe(4);
    s.button(1, true);
    s.key(0x41, false, 0);
    vi.advanceTimersByTime(HEARTBEAT_MS * 2);
    expect(beats()).toBe(6); // the button is still down: one heartbeat, not two
    s.button(1, false);
    vi.advanceTimersByTime(HEARTBEAT_MS * 4);
    expect(beats()).toBe(6); // stops when the last thing is released
    s.key(0x42, true, 0);
    s.releaseAll();
    vi.advanceTimersByTime(HEARTBEAT_MS * 4);
    expect(beats()).toBe(6); // and on releaseAll
    expect(vi.getTimerCount()).toBe(0);
  });

  it('releaseAll lets go of every held key and button once', () => {
    const { s, out } = sender();
    s.key(0xa0, true, 1);
    s.key(0x41, true, 1);
    s.key(0x41, false, 1);
    s.button(3, true);
    out.length = 0;
    s.releaseAll();
    expect(out).toEqual([[...keyFrame(0xa0, false, 0)], [...buttonFrame(3, false)]]);
    s.releaseAll();
    expect(out.length).toBe(2);
  });
});

/// Plays the browser: the canvas, window and document as plain EventTargets.
function env() {
  const canvas = Object.assign(new EventTarget(), {
    requestPointerLock: vi.fn(),
    focus: vi.fn(() => (doc.activeElement = canvas)),
    blur: vi.fn(() => (doc.activeElement = null)),
  });
  const doc = Object.assign(new EventTarget(), {
    pointerLockElement: null as unknown,
    activeElement: null as unknown,
    visibilityState: 'visible',
    focused: true,
    hasFocus() {
      return this.focused;
    },
  });
  const win = new EventTarget();
  const lock = () => {
    canvas.dispatchEvent(new Event('click')); // asks for the lock and focuses
    doc.pointerLockElement = canvas;
    doc.dispatchEvent(new Event('pointerlockchange'));
  };
  /// Headless Chromium's order: the lock is in place and the cursor jumps before
  /// `pointerlockchange` fires.
  const lockJumpFirst = () => {
    canvas.dispatchEvent(new Event('click'));
    doc.pointerLockElement = canvas;
    doc.dispatchEvent(Object.assign(new Event('mousemove'), { movementX: -640, movementY: -360 }));
    doc.dispatchEvent(new Event('pointerlockchange'));
  };
  return { canvas, doc, win, lock, lockJumpFirst };
}

const ev = (type: string, props: Record<string, unknown> = {}) => {
  const e = Object.assign(new Event(type, { cancelable: true }), { shiftKey: false, ctrlKey: false, altKey: false, metaKey: false }, props);
  return e;
};

describe('attach', () => {
  let close: (v?: unknown) => void;
  const setup = () => {
    const e = env();
    const { s, out } = sender();
    const closed = new Promise((r) => (close = r));
    attach(s, e, closed);
    return { ...e, s, out };
  };

  it('removes every listener once the transport closes', async () => {
    const e = env();
    const targets = [e.canvas, e.doc, e.win];
    const adds = targets.map((t) => vi.spyOn(t, 'addEventListener'));
    const { s, out } = sender();
    let end!: () => void;
    attach(s, e, new Promise<void>((r) => (end = r)));
    const signals = adds.flatMap((a) => a.mock.calls.map((c) => (c[2] as AddEventListenerOptions).signal));
    expect(signals.length).toBe(13);
    expect(signals.every((x) => x && !x.aborted)).toBe(true);
    end();
    await Promise.resolve();
    await Promise.resolve();
    expect(signals.every((x) => x!.aborted)).toBe(true);
    e.lock();
    e.win.dispatchEvent(ev('keydown', { code: 'KeyA', key: 'a', repeat: false }));
    expect(e.canvas.requestPointerLock).not.toHaveBeenCalled();
    expect(out).toEqual([]);
  });

  it('a click asks for pointer lock and is not sent', () => {
    const { canvas, out } = setup();
    canvas.dispatchEvent(ev('mousedown', { button: 0 }));
    canvas.dispatchEvent(ev('click', { button: 0 }));
    expect(canvas.requestPointerLock).toHaveBeenCalled();
    expect(out).toEqual([]);
  });

  it('sends keys by code while captured, with preventDefault, and skips repeats', () => {
    const { win, lock, out } = setup();
    const k = ev('keydown', { code: 'KeyA', key: 'q', repeat: false }); // AZERTY: code still KeyA
    win.dispatchEvent(k);
    expect(out).toEqual([]); // not captured yet
    lock();
    win.dispatchEvent(k);
    win.dispatchEvent(ev('keydown', { code: 'KeyA', repeat: true }));
    win.dispatchEvent(ev('keyup', { code: 'KeyA', shiftKey: true }));
    expect(out).toEqual([[...keyFrame(0x41, true, 0)], [...keyFrame(0x41, false, 1)]]);
    expect(k.defaultPrevented).toBe(true);
  });

  it('never sends Escape without the key lock (the browser leaves pointer lock on it)', () => {
    const { win, lock, out } = setup();
    lock();
    win.dispatchEvent(ev('keydown', { code: 'Escape' }));
    win.dispatchEvent(ev('keyup', { code: 'Escape' }));
    expect(out).toEqual([]);
  });

  describe('Escape with the key lock on', () => {
    const lockedSetup = (on = true) => {
      const e = env();
      const { s, out } = sender();
      attach(s, { ...e, escToHost: () => on }, new Promise(() => {}));
      e.lock();
      return { ...e, out };
    };

    it('a tap goes to the host as down then up, on release', () => {
      const { win, out } = lockedSetup();
      const d = ev('keydown', { code: 'Escape', repeat: false });
      win.dispatchEvent(d);
      win.dispatchEvent(ev('keydown', { code: 'Escape', repeat: true }));
      expect(out, 'nothing until the key is up: it may be a hold').toEqual([]);
      expect(d.defaultPrevented).toBe(true);
      win.dispatchEvent(ev('keyup', { code: 'Escape' }));
      expect(out).toEqual([[...keyFrame(0x1b, true, 0)], [...keyFrame(0x1b, false, 0)]]);
    });

    it('a hold that frees the mouse sends nothing', () => {
      const { win, doc, out } = lockedSetup();
      win.dispatchEvent(ev('keydown', { code: 'Escape', repeat: false }));
      doc.pointerLockElement = null; // the page's hold-Esc let go of the lock
      doc.dispatchEvent(ev('pointerlockchange'));
      win.dispatchEvent(ev('keyup', { code: 'Escape' }));
      expect(out).toEqual([]);
    });

    it('a keyup with no keydown seen (pressed before capture) sends nothing', () => {
      const { win, out } = lockedSetup();
      win.dispatchEvent(ev('keyup', { code: 'Escape' }));
      expect(out).toEqual([]);
    });

    it('the lock turned off (fullscreen left) sends nothing', () => {
      const { win, out } = lockedSetup(false);
      win.dispatchEvent(ev('keydown', { code: 'Escape', repeat: false }));
      win.dispatchEvent(ev('keyup', { code: 'Escape' }));
      expect(out).toEqual([]);
    });
  });

  it('mouse motion, buttons and wheel only while locked', () => {
    const { canvas, doc, lock, out } = setup();
    canvas.focus();
    doc.dispatchEvent(ev('mousemove', { movementX: 9, movementY: 9 }));
    canvas.dispatchEvent(ev('mousedown', { button: 2 }));
    canvas.dispatchEvent(ev('wheel', { deltaY: 100, deltaMode: 0 }));
    vi.advanceTimersByTime(FLUSH_MS);
    expect(out).toEqual([]);
    lock();
    doc.dispatchEvent(ev('mousemove', { movementX: 0, movementY: 0 }));
    doc.dispatchEvent(ev('mousemove', { movementX: -640, movementY: -360 })); // the jump into the lock
    doc.dispatchEvent(ev('mousemove', { movementX: 5, movementY: -5 }));
    canvas.dispatchEvent(ev('mousedown', { button: 2 }));
    canvas.dispatchEvent(ev('mouseup', { button: 2 }));
    canvas.dispatchEvent(ev('wheel', { deltaY: 100, deltaMode: 0 }));
    vi.advanceTimersByTime(FLUSH_MS);
    expect(out).toEqual([[...moveFrame(5, -5)], [...buttonFrame(3, true)], [...buttonFrame(3, false)], [...scrollFrame(-120)]]);
  });

  it('drops the cursor jump into the lock even when it comes before pointerlockchange', () => {
    const { doc, lockJumpFirst, out } = setup();
    lockJumpFirst();
    doc.dispatchEvent(ev('mousemove', { movementX: 5, movementY: 0 }));
    vi.advanceTimersByTime(FLUSH_MS);
    expect(out).toEqual([[...moveFrame(5, 0)]]);
  });

  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const held = (x: ReturnType<typeof setup>) => {
    x.lock();
    x.win.dispatchEvent(ev('keydown', { code: 'ShiftLeft', shiftKey: true }));
    x.canvas.dispatchEvent(ev('mousedown', { button: 0 }));
    x.out.length = 0;
  };
  const released = [[...keyFrame(0xa0, false, 0)], [...buttonFrame(1, false)]];

  for (const [name, fire] of [
    ['window blur', (x: ReturnType<typeof setup>) => x.win.dispatchEvent(ev('blur'))],
    [
      'visibilitychange to hidden',
      (x: ReturnType<typeof setup>) => {
        x.doc.visibilityState = 'hidden';
        x.doc.dispatchEvent(ev('visibilitychange'));
      },
    ],
    ['pagehide', (x: ReturnType<typeof setup>) => x.win.dispatchEvent(ev('pagehide'))],
    [
      'pointer lock loss',
      (x: ReturnType<typeof setup>) => {
        x.doc.pointerLockElement = null;
        x.doc.dispatchEvent(ev('pointerlockchange'));
      },
    ],
  ] as const) {
    it(`releases everything on ${name}`, () => {
      const x = setup();
      held(x);
      fire(x);
      expect(x.out).toEqual(released);
    });
  }

  it('pointer lock loss also ends keyboard capture', () => {
    const x = setup();
    held(x);
    x.doc.pointerLockElement = null;
    x.doc.dispatchEvent(ev('pointerlockchange'));
    x.out.length = 0;
    x.win.dispatchEvent(ev('keydown', { code: 'KeyB' }));
    expect(x.out).toEqual([]);
  });

  it('releases a held key when the canvas loses focus without the mouse lock (the bar, the menu)', () => {
    const { canvas, doc, win, out } = setup();
    canvas.focus(); // keyboard-only capture: Chrome refused the lock
    win.dispatchEvent(ev('keydown', { code: 'KeyW' }));
    doc.activeElement = null; // a click on a button of the page
    canvas.dispatchEvent(ev('blur'));
    win.dispatchEvent(ev('keyup', { code: 'KeyW' })); // not captured any more
    vi.advanceTimersByTime(HEARTBEAT_MS * 8);
    expect(out).toEqual([[...keyFrame(0x57, true, 0)], [...keyFrame(0x57, false, 0)]]); // and no heartbeat
  });

  it('keeps a held key when the canvas loses focus while the mouse is locked', () => {
    const { canvas, doc, win, lock, out } = setup();
    lock();
    win.dispatchEvent(ev('keydown', { code: 'KeyW' }));
    doc.activeElement = null;
    canvas.dispatchEvent(ev('blur'));
    expect(out).toEqual([[...keyFrame(0x57, true, 0)]]);
    win.dispatchEvent(ev('keyup', { code: 'KeyW' })); // still captured: the key-up arrives
    expect(out.at(-1)).toEqual([...keyFrame(0x57, false, 0)]);
  });

  it('a long hold stays down for minutes', () => {
    const { win, lock, out } = setup();
    lock();
    win.dispatchEvent(ev('keydown', { code: 'KeyW', repeat: false }));
    for (let i = 0; i < 600; i++) {
      win.dispatchEvent(ev('keydown', { code: 'KeyW', repeat: true }));
      vi.advanceTimersByTime(500);
    }
    expect(out.filter((f) => f[1] === KIND_KEY)).toEqual([[...keyFrame(0x57, true, 0)]]);
  });

  it('reports a key whose key-up never came when it is pressed again, by code only', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { s, win, lock } = setup();
    lock();
    win.dispatchEvent(ev('keydown', { code: 'KeyW', repeat: false }));
    vi.advanceTimersByTime(3000);
    win.dispatchEvent(ev('keydown', { code: 'KeyW', repeat: true })); // an ordinary repeat
    expect(warn).not.toHaveBeenCalled();
    win.dispatchEvent(ev('keydown', { code: 'KeyW', repeat: false })); // the tap that frees it
    expect(s.stats.missedUps).toBe(1);
    expect(warn.mock.calls).toEqual([['input: KeyW was pressed again with no key-up seen (down for 3.0 s)']]);
    warn.mockRestore();
  });

  it('releases everything when the transport closes', async () => {
    const x = setup();
    held(x);
    close();
    await vi.runAllTimersAsync();
    expect(x.out).toEqual(released);
  });
});

describe('sendCode (on-screen keys)', () => {
  it('sends a known code with its modifiers and refuses an unknown one', () => {
    const out: number[][] = [];
    const s = new InputSender((f) => (out.push([...f]), true));
    expect(sendCode(s, 'F5', true, 2)).toBe(true);
    expect(sendCode(s, 'F5', false, 2)).toBe(true);
    expect(sendCode(s, 'NoSuchKey', true)).toBe(false);
    expect(out).toEqual([[...keyFrame(0x74, true, 2)], [...keyFrame(0x74, false, 2)]]);
    s.releaseAll();
  });
});

describe('with a second window', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function rig() {
    const e = env();
    const { s, out } = sender();
    const second = new SecondWindow();
    let end!: () => void;
    attach(s, { ...e, second }, new Promise<void>((r) => (end = r)));
    const canvas = Object.assign(new EventTarget(), { blur: vi.fn(() => (win.document.activeElement = null)) });
    const win = Object.assign(new EventTarget(), {
      document: { focused: false, activeElement: canvas as unknown, hasFocus: () => win.document.focused as boolean },
      navigator: { getGamepads: () => [] },
      setTimeout: (f: () => void, ms: number) => setTimeout(f, ms),
      setInterval: (f: () => void, ms: number) => setInterval(f, ms) as unknown as number,
      clearInterval: (id: number) => clearInterval(id),
    });
    const at = vi.fn((_: 'main' | 'second', p: { clientX: number; clientY: number }, clamp: boolean) =>
      p.clientX >= 0 || clamp ? { x: Math.max(0, p.clientX), y: p.clientY } : null,
    );
    second.open({ win, canvas, at });
    /// The browser's order: the old window loses the focus (its canvas blurs but stays active), then the new one has it.
    const toSecond = () => {
      e.doc.focused = false;
      e.canvas.dispatchEvent(new Event('blur'));
      e.win.dispatchEvent(new Event('blur'));
      win.document.focused = true;
    };
    const toMain = () => {
      win.document.focused = false;
      canvas.dispatchEvent(new Event('blur'));
      win.dispatchEvent(new Event('blur'));
      e.doc.focused = true;
    };
    const press = (w: EventTarget, type: string) => w.dispatchEvent(ev(type, { code: 'KeyX', repeat: false }));
    return { ...e, s, out, second, end, two: { win, canvas }, at, toSecond, toMain, press };
  }
  const DOWN = [...keyFrame(0x58, true, 0)];
  const UP = [...keyFrame(0x58, false, 0)];
  const keysIn = (out: number[][]) => out.filter((f) => f[1] === KIND_KEY);

  it('a key held while the focus moves to the other window stays held, and lets go there', () => {
    const r = rig();
    r.canvas.focus();
    r.press(r.win, 'keydown');
    r.toSecond();
    vi.advanceTimersByTime(500);
    expect(keysIn(r.out)).toEqual([DOWN]);
    r.press(r.two.win, 'keyup');
    expect(keysIn(r.out)).toEqual([DOWN, UP]);
    r.press(r.two.win, 'keydown');
    r.toMain();
    vi.advanceTimersByTime(500);
    r.press(r.win, 'keyup');
    expect(keysIn(r.out)).toEqual([DOWN, UP, DOWN, UP]);
  });

  it('is released once neither window has the focus', () => {
    const r = rig();
    r.toSecond();
    r.press(r.two.win, 'keydown');
    r.two.win.document.focused = false;
    r.two.win.dispatchEvent(new Event('blur'));
    vi.advanceTimersByTime(FOCUS_GRACE_MS);
    expect(keysIn(r.out)).toEqual([DOWN, UP]);
  });

  it('is released when the focus comes back to the main page but not to its picture', () => {
    const r = rig();
    r.toSecond();
    r.press(r.two.win, 'keydown');
    r.doc.activeElement = {}; // a button on the ghost bar was clicked: the key-up will not reach the game
    r.toMain();
    vi.advanceTimersByTime(FOCUS_GRACE_MS);
    expect(keysIn(r.out)).toEqual([DOWN, UP]);
  });

  it('is released at once when the focus leaves a picture inside its own window', () => {
    const r = rig();
    r.canvas.focus();
    r.press(r.win, 'keydown');
    r.doc.activeElement = null;
    r.canvas.dispatchEvent(new Event('blur'));
    expect(keysIn(r.out)).toEqual([DOWN, UP]);
  });

  it('closing it releases what is held and takes its listeners off', () => {
    const r = rig();
    r.toSecond();
    r.press(r.two.win, 'keydown');
    r.second.close();
    expect(keysIn(r.out)).toEqual([DOWN, UP]);
    r.press(r.two.win, 'keydown');
    expect(keysIn(r.out).length).toBe(2);
    r.canvas.dispatchEvent(new Event('click'));
    expect(r.canvas.requestPointerLock, 'the main window locks the mouse again').toHaveBeenCalled();
  });

  it('a new connection follows the window that is already open, and the old one lets go of it', async () => {
    const r = rig();
    r.end();
    await vi.advanceTimersByTimeAsync(0);
    const { s, out } = sender();
    const e = env();
    attach(s, { ...e, second: r.second }, new Promise(() => {}));
    r.toSecond();
    r.press(r.two.win, 'keydown');
    expect([keysIn(r.out), keysIn(out)]).toEqual([[], [DOWN]]);
  });

  it('Escape there gives the keys back to that window', () => {
    const r = rig();
    r.toSecond();
    r.two.win.dispatchEvent(ev('keydown', { code: 'Escape' }));
    expect(r.two.canvas.blur).toHaveBeenCalled();
    r.press(r.two.win, 'keydown');
    expect(keysIn(r.out)).toEqual([]);
  });

  it('the pointer is a stylus in both windows: place, press, drag past the edge, release', () => {
    const r = rig();
    const p = (type: string, x: number, o = {}) => ev(type, { clientX: x, clientY: 5, button: 0, pointerId: 1, ...o });
    for (const [where, c] of [
      ['main', r.canvas],
      ['second', r.two.canvas],
    ] as const) {
      r.out.length = 0;
      c.dispatchEvent(p('pointermove', 9)); // no press: the host's pointer goes along
      c.dispatchEvent(p('pointerdown', 10));
      c.dispatchEvent(p('pointermove', -20)); // off the screen
      c.dispatchEvent(p('pointermove', 50, { pointerId: 2 })); // another finger
      c.dispatchEvent(p('pointerup', 12));
      c.dispatchEvent(p('lostpointercapture', 12));
      expect(r.at.mock.lastCall?.[0]).toBe(where);
      expect(r.out).toEqual(
        [pointFrame(9, 5), pointFrame(10, 5), buttonFrame(1, true), pointFrame(0, 5), pointFrame(12, 5), buttonFrame(1, false)].map((f) => [
          ...f,
        ]),
      );
    }
    r.out.length = 0;
    r.canvas.dispatchEvent(p('pointerdown', -1)); // not on the touch screen
    r.canvas.dispatchEvent(p('pointerdown', 10, { button: 2 }));
    r.canvas.dispatchEvent(ev('click'));
    expect(r.out).toEqual([]);
    expect(r.canvas.requestPointerLock).not.toHaveBeenCalled();
  });

  it('a full stream may drop a moving stylus but never the place of a press', () => {
    const sent: [number, boolean][] = [];
    const s = new InputSender((f, droppable) => (sent.push([f[1], droppable]), !droppable));
    s.point(1, 1);
    s.point(2, 2, true);
    expect(sent).toEqual([
      [KIND_POINT, true],
      [KIND_POINT, false],
    ]);
    expect(s.stats).toMatchObject({ moves: 1, dropped: 1 });
    expect([...pointFrame(0x1234, ABS_MAX)]).toEqual([5, KIND_POINT, 0x34, 0x12, 0xff, 0x7f]);
  });
});

describe('SecondWindow.pads', () => {
  const pad = { connected: true } as Gamepad;
  const nav = (...l: (Gamepad | null)[]) => ({ getGamepads: () => l });
  const open = (focused: boolean, l: (Gamepad | null)[]) => {
    const w = new SecondWindow();
    const win = Object.assign(new EventTarget(), { document: { hasFocus: () => focused, activeElement: null }, navigator: nav(...l) });
    w.open({ win: win as never, canvas: Object.assign(new EventTarget(), { blur() {} }), at: () => null });
    return w;
  };
  it("reads the focused window's list, or the other's while that one still shows none", () => {
    const [a, b] = [
      { ...pad, index: 0 },
      { ...pad, index: 0 },
    ] as Gamepad[];
    expect(open(true, [b]).pads(nav(a))[0]).toBe(b);
    expect(open(false, [b]).pads(nav(a))[0]).toBe(a);
    expect(open(true, [null]).pads(nav(a))[0], 'no button pressed there yet').toBe(a);
    expect(new SecondWindow().pads(nav(a))[0]).toBe(a);
  });
});
