// The controller's extra buttons on the Stream page, on a made-up WebHID and pad (test/hid.ts): each does its action once,
// and nothing of it goes to the game. The transport and the decoder are fakes.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { api, type StreamInfo } from '../../state/api';
import { DEFAULTS, settings } from '../../state/settings';
import type { ExtraActions } from '../../lib/padextras';
import Toasts from '../../shell/Toasts.svelte';
import { frames } from '../../test/frames';
import { FakeHid, FakePad, padReport } from '../../test/hid';
import Stream from './Stream.svelte';

const fake = vi.hoisted(() => ({ first: [] as (() => void)[] }));
vi.mock('../../lib/video', async (real) => ({
  ...(await real<typeof import('../../lib/video')>()),
  startVideo: (_t: unknown, canvas: HTMLCanvasElement, _d: unknown, onPicture: (f: unknown) => void) => {
    fake.first.push(() => ((canvas.width = 640), onPicture({})));
    return { stats: { framesPresented: 0 }, done: new Promise(() => {}) };
  },
}));
vi.mock('../../lib/audio', () => ({ startAudio: async () => ({}) }));

const live: StreamInfo = {
  state: 'live',
  preset: 'balanced',
  codec: 'h264',
  appid: 10,
  gameId: 'steam:10',
  wt: 'https://127.0.0.1:4469/x',
  hash: '00'.repeat(32),
};
// The page has one reader, which keeps its listeners on the first WebHID it sees: one fake for the whole file.
const hid = new FakeHid();
let pad: FakePad;
let sent: Uint8Array[];
let padSeen: boolean;

const menu = () => page.getByRole('dialog', { name: 'Menu', exact: true });
const keys = () => page.getByRole('dialog', { name: 'On-screen keys' });
const stats = () => page.getByRole('button', { name: 'Stats', exact: true });
/** Buttons down in any pad frame that went to the host. */
const toGame = () => sent.filter((f) => f[1] === 0x15 && (f[3] || f[4])).length;
const tapExtra = (...b: Parameters<FakePad['hold']>) => (pad.hold(...b), pad.hold());

async function stream(actions: Partial<ExtraActions> = {}, on = true) {
  settings.set({ ...DEFAULTS, padExtras: on, padActions: { ...DEFAULTS.padActions, ...actions } });
  const r = await render(Stream);
  await expect.poll(() => fake.first.length, { timeout: 5000 }).toBe(1);
  fake.first[0]();
  if (on) await expect.poll(() => pad.opened).toBe(true);
  pad.hold(); // the first report: nothing is down
  return r;
}

beforeEach(() => {
  fake.first = [];
  sent = [];
  padSeen = true;
  pad = new FakePad();
  hid.allowed = [pad];
  Object.defineProperty(navigator, 'hid', { value: hid, configurable: true });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.stubGlobal(
    'WebTransport',
    class {
      ready = Promise.resolve();
      end!: () => void;
      closed = new Promise<void>((r) => (this.end = r));
      close() {
        this.end();
      }
      async createBidirectionalStream() {
        return { readable: new ReadableStream(), writable: new WritableStream({ write: (f) => void sent.push(f) }) };
      }
    },
  );
  vi.spyOn(navigator, 'getGamepads').mockImplementation(() =>
    padSeen
      ? [
          {
            index: 0,
            id: '8BitDo Ultimate 2 Wireless (STANDARD GAMEPAD Vendor: 2dc8 Product: 6012)',
            connected: true,
            mapping: 'standard',
            timestamp: 0,
            axes: [0, 0, 0, 0],
            buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
          } as unknown as Gamepad,
        ]
      : [],
  );
  vi.spyOn(api, 'stream').mockResolvedValue(live);
  vi.spyOn(api, 'games').mockResolvedValue({ games: [], ownedAvailable: true });
  vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
  vi.spyOn(api, 'play').mockResolvedValue({ desktop: false, live: false, steamShown: false, game: null, error: null });
});
afterEach(() => {
  settings.set({ ...DEFAULTS });
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'hid');
});

describe('presses', () => {
  it('L4 opens the menu and closes it again; the game gets nothing', async () => {
    await stream();
    tapExtra('L4');
    await expect.element(menu()).toBeInTheDocument();
    tapExtra('L4');
    await expect.element(menu()).not.toBeInTheDocument();
    await frames(6);
    expect(toGame()).toBe(0);
  });

  it('R4 shows the stats once however long it is held; a paddle does nothing until it is given something', async () => {
    await stream();
    for (let i = 0; i < 100; i++) pad.hold('R4', 'PL', 'PR');
    await expect.element(stats()).toHaveAttribute('aria-pressed', 'true');
    pad.hold();
    settings.update((s) => ({ ...s, padActions: { ...s.padActions, PL: 'keys' } }));
    tapExtra('PL');
    await expect.element(keys()).toBeInTheDocument();
  });

  it('older firmware works the same', async () => {
    await stream({ PR: 'mute' });
    hid.unplug(pad);
    pad = new FakePad();
    hid.plug(pad);
    await expect.poll(() => pad.opened).toBe(true);
    pad.send(padReport([], { length: 12 }));
    pad.send(padReport(['PR'], { length: 12 }));
    await expect.element(page.getByRole('button', { name: 'Unmute' })).toBeInTheDocument();
  });

  it('without the focus a press does nothing, and it is no press when the focus is back', async () => {
    await stream();
    vi.mocked(document.hasFocus).mockReturnValue(false);
    pad.hold('R4');
    vi.mocked(document.hasFocus).mockReturnValue(true);
    pad.hold('R4');
    await frames();
    await expect.element(stats()).toHaveAttribute('aria-pressed', 'false');
    pad.hold();
    pad.hold('R4');
    await expect.element(stats()).toHaveAttribute('aria-pressed', 'true');
  });

  it('fullscreen without a click just before says what Chrome wants', async () => {
    vi.spyOn(navigator, 'userActivation', 'get').mockReturnValue({ isActive: false, hasBeenActive: true });
    await render(Toasts);
    await stream({ R4: 'fullscreen' });
    tapExtra('R4');
    await expect.element(page.getByText(/Chrome wants a click or a key/)).toBeInTheDocument();
  });
});

describe('the battery in the bar', () => {
  const tip = () => document.querySelector('.padchip')?.textContent?.replace(/\s+/g, ' ').trim();
  it('shows the level, and goes when the pad does', async () => {
    await stream();
    await expect.poll(tip).toBe('82% Controller: 8BitDo Ultimate 2 Wireless · slot 1 / Battery 82%');
    pad.send(padReport([], { battery: 12 }));
    await expect.poll(() => document.querySelector('.bat.low')?.textContent).toBe('12%');
    hid.unplug(pad);
    await expect.poll(tip).toBe('Controller: 8BitDo Ultimate 2 Wireless · slot 1 / Extra buttons are not connected (Settings, Controller)');
    padSeen = false;
    await expect.poll(tip).toBeUndefined();
  });
});

describe('as before', () => {
  it('off in Settings: the pad is never opened and nothing is said', async () => {
    await stream({}, false);
    tapExtra('L4');
    await frames(6);
    expect(pad.opens).toBe(0);
    expect(menu().query()).toBeNull();
    await expect
      .poll(() => document.querySelector('.padchip')?.textContent?.trim())
      .toBe('Controller: 8BitDo Ultimate 2 Wireless · slot 1');
  });
  it('leaving the page closes the pad', async () => {
    const r = await stream();
    await r.unmount();
    await expect.poll(() => pad.opened).toBe(false);
  });
});
