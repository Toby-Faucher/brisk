// What the player sees and can do while there is no picture: connecting, a drop, stopping, and with only a controller.
// The transport and the decoder are fakes; `draw()` is the first picture of the newest connection.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { navigate } from 'astro:transitions/client';
import { api, type StreamInfo } from '../../state/api';
import { testGame } from '../../test/game';
import QuitDialog, { askQuit } from '../../shell/QuitDialog.svelte';
import { PAD } from '../../lib/padnav';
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
const idle: StreamInfo = { state: 'idle', preset: null, codec: null, appid: null, wt: null, hash: null };
const draw = () => fake.first.at(-1)!();
let drop: () => void;
let refuse = false;
let sent: Uint8Array[];
let pressed: number[] | null; // null: no controller

const canvases = () => [...document.querySelectorAll('.stage canvas')];
const pill = (text: string) => expect.element(page.getByText(text, { exact: true }));
const frames = (n = 3) => new Promise<void>((r) => requestAnimationFrame(() => (n > 1 ? void frames(n - 1).then(r) : r())));
const connected = async (n: number) => {
  await expect.poll(() => fake.first.length, { timeout: 5000 }).toBe(n);
  await frames();
};
async function tap(b: number) {
  pressed = [b];
  await frames();
  pressed = [];
  await frames();
}
async function chord() {
  pressed = [PAD.BACK, PAD.START];
  await expect.element(page.getByRole('dialog', { name: 'On-screen keys' })).toBeInTheDocument();
  pressed = [];
  await frames();
}

beforeEach(() => {
  fake.first = [];
  sent = [];
  refuse = false;
  pressed = null;
  vi.mocked(navigate).mockClear();
  vi.stubGlobal(
    'WebTransport',
    class {
      ready = refuse ? Promise.reject(new Error('refused')) : Promise.resolve();
      end!: () => void;
      closed = new Promise<void>((r) => (drop = this.end = r));
      close() {
        this.end();
      }
      async createBidirectionalStream() {
        return { readable: new ReadableStream(), writable: new WritableStream({ write: (f) => void sent.push(f) }) };
      }
    },
  );
  vi.spyOn(navigator, 'getGamepads').mockImplementation(() =>
    pressed
      ? [
          {
            index: 0,
            id: 'pad',
            connected: true,
            mapping: 'standard',
            timestamp: 0,
            axes: [0, 0, 0, 0],
            buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed!.includes(i), value: Number(pressed!.includes(i)) })),
          } as unknown as Gamepad,
        ]
      : [],
  );
  vi.spyOn(api, 'stream').mockResolvedValue(live);
  vi.spyOn(api, 'games').mockResolvedValue({
    games: [testGame({ id: 'steam:10', appid: 10, name: 'Half-Life', running: true })],
    ownedAvailable: true,
    idScheme: 1,
  });
  vi.spyOn(api, 'prefs').mockResolvedValue({ prefs: {} });
  vi.spyOn(api, 'play').mockResolvedValue({ desktop: false, live: false, steamShown: false, game: null, error: null });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('no picture yet', () => {
  it('says so until the first picture, not only until the connection', async () => {
    await render(Stream);
    await connected(1);
    await pill('Connecting to the host…').toBeInTheDocument();
    draw();
    await pill('Connecting to the host…').not.toBeInTheDocument();
  });

  it('a slow answer from the host is not a black page', async () => {
    vi.mocked(api.stream).mockReturnValue(new Promise(() => {}));
    await render(Stream);
    expect(page.getByText('Connecting to the host…').query()).toBeNull(); // no flash when it is quick
    await pill('Connecting to the host…').toBeInTheDocument();
  });

  it('a drop keeps the last picture and says it reconnects; the keys go on to the game', async () => {
    await render(Stream);
    await connected(1);
    draw();
    const [old] = canvases();
    (old as HTMLElement).focus();
    drop();
    await pill('Reconnecting…').toBeInTheDocument();
    expect(canvases()).toEqual([old]);
    await connected(2);
    expect(canvases().at(-1)).toBe(old); // still on top of the new, black one
    expect(document.activeElement).toBe(canvases()[0]);
    expect(document.activeElement).not.toBe(old);
    draw();
    await pill('Reconnecting…').not.toBeInTheDocument();
    expect(canvases()).toHaveLength(1);
    expect(document.activeElement).toBe(canvases()[0]);
    sent = [];
    await userEvent.keyboard('w');
    expect(sent.length).toBeGreaterThan(0);
  });

  it('stopping answers the click at once, and asks the host once', async () => {
    let stopped!: () => void;
    const stop = vi.spyOn(api, 'stopStream').mockImplementation(() => new Promise((r) => (stopped = () => r(idle))));
    await render(Stream);
    await connected(1);
    draw();
    const b = page.getByRole('button', { name: 'Stop stream' }).element() as HTMLElement;
    b.click();
    b.click();
    await pill('Stopping the stream…').toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();
    stopped();
    await expect.poll(() => vi.mocked(navigate).mock.calls).toEqual([['/library']]);
    expect(stop).toHaveBeenCalledTimes(1);
  });
});

describe('no picture for long', () => {
  const button = (name: string) => page.getByRole('button', { name, exact: true });

  it('a reconnect that takes long offers to stop, a quick one does not', async () => {
    await render(Stream, { waits: [400, 60_000] });
    await connected(1);
    draw();
    refuse = true;
    drop();
    await pill('Reconnecting…').toBeInTheDocument();
    expect(document.querySelector('.pill button')).toBeNull();
    await expect.poll(() => document.querySelector('.pill button')?.textContent).toBe('Stop stream');
  });

  it('then a card says so; Try again connects anew and the picture clears it', async () => {
    pressed = [];
    await render(Stream, { waits: [50, 300] });
    await connected(1);
    await expect.element(page.getByText('Still no picture')).toBeInTheDocument();
    await expect.element(button('Try again')).toHaveFocus(); // the harmless one, for a controller
    await tap(PAD.A);
    await connected(2);
    draw();
    await expect.element(page.getByText('Still no picture')).not.toBeInTheDocument();
  });

  it('a host that never answers leaves a way out', async () => {
    vi.mocked(api.stream).mockReturnValue(new Promise(() => {}));
    await render(Stream, { waits: [50, 700] });
    await expect.element(page.getByText('No answer yet')).toBeInTheDocument();
    await expect.element(page.getByRole('link', { name: 'Library' })).toBeInTheDocument();
  });
});

describe('with only a controller', () => {
  const menu = () => page.getByRole('dialog', { name: 'Menu', exact: true });
  const openMenu = async () => {
    await render(Stream);
    await connected(1);
    draw();
    pressed = [];
    await frames();
    await chord();
    await tap(PAD.UP); // the last row: All keys, Menu, Close
    await tap(PAD.RIGHT);
    await tap(PAD.A);
    await expect.element(menu()).toBeInTheDocument();
    await frames();
  };

  it('the menu opens from the keys, moves, and the game gets none of it', async () => {
    await openMenu();
    await expect.element(page.getByRole('button', { name: 'Back to stream' })).toHaveFocus();
    sent = [];
    await tap(PAD.DOWN);
    await expect.element(page.getByRole('button', { name: 'Quit Half-Life' })).toHaveFocus();
    pressed = [PAD.B];
    await expect.element(menu()).not.toBeInTheDocument();
    await frames(6);
    const downs = () => sent.filter((f) => f[1] === 0x15 && (f[3] || f[4])).length;
    expect(downs()).toBe(0); // B closed the menu: it is not a B for the game while it is still down
  });

  it('Quit goes on to the question, which starts on Cancel', async () => {
    await render(QuitDialog);
    await openMenu();
    await tap(PAD.DOWN);
    await tap(PAD.A);
    await expect.element(page.getByRole('dialog', { name: 'Quit Half-Life?' })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await tap(PAD.B);
    await expect.element(page.getByRole('dialog', { name: 'Quit Half-Life?' })).not.toBeInTheDocument();
  });

  it('a Quit asked for elsewhere is not answered here: the Library, or the game, has the controller then', async () => {
    const quit = vi.spyOn(api, 'quit').mockResolvedValue({ state: 'closed' });
    pressed = [];
    await render(QuitDialog);
    askQuit(testGame({ id: 'steam:10', appid: 10, name: 'Half-Life', running: true }));
    const ask = page.getByRole('dialog', { name: 'Quit Half-Life?' });
    await expect.element(ask).toBeInTheDocument();
    (page.getByRole('button', { name: 'Quit', exact: true }).element() as HTMLElement).focus();
    await tap(PAD.A);
    await tap(PAD.B);
    expect(quit).not.toHaveBeenCalled();
    await expect.element(ask).toBeInTheDocument();
    await userEvent.keyboard('{Escape}');
    await expect.element(ask).not.toBeInTheDocument();
  });

  it('Start has the focus when nothing streams, and only with a controller', async () => {
    vi.mocked(api.stream).mockResolvedValue(idle);
    const start = vi.spyOn(api, 'startStream').mockReturnValue(new Promise(() => {}));
    const r = await render(Stream);
    await expect.element(page.getByRole('button', { name: 'Start' })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Start' })).not.toHaveFocus();
    await r.unmount();
    pressed = [];
    await render(Stream);
    await expect.element(page.getByRole('button', { name: 'Start' })).toHaveFocus();
    await tap(PAD.A);
    await expect.poll(() => start.mock.calls.length).toBe(1);
  });
});
