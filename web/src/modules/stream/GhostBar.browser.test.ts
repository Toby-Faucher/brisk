import { describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import GhostBar from './GhostBar.svelte';
import Toasts, { toast } from '../../shell/Toasts.svelte';

const props = (extra = {}) => ({
  host: 'bawn',
  rttMs: 5,
  preset: 'balanced' as const,
  codec: 'h264' as const,
  captured: false,
  clipDenied: false,
  upload: null,
  onfiles: vi.fn(),
  onvolume: vi.fn(),
  micOn: false,
  onmic: vi.fn(),
  oncapture: vi.fn(),
  onquality: vi.fn(),
  onforget: vi.fn(),
  onfullscreen: vi.fn(),
  ondisconnect: vi.fn(),
  onshot: vi.fn(),
  onreplay: vi.fn(),
  onkey: vi.fn(),
  ...extra,
});

describe('parked off screen', () => {
  it('is not drawn, but keeps its buttons; the top edge brings it out', async () => {
    await render(GhostBar, { props: props() });
    const bar = page.getByRole('toolbar', { name: 'Stream controls' }).element();
    expect(getComputedStyle(bar).opacity).toBe('0');
    await userEvent.tab();
    expect(bar.contains(document.activeElement)).toBe(true);
    document.dispatchEvent(new MouseEvent('mousemove', { clientY: 0 }));
    await expect.poll(() => getComputedStyle(bar).opacity).toBe('1');
  });
});

describe('screenshot button', () => {
  it('calls onshot, and the tip says when the game keeps the shot', async () => {
    const p = props();
    await render(GhostBar, { props: p });
    (page.getByRole('button', { name: 'Screenshot' }).element() as HTMLElement).click(); // the bar is parked off screen
    expect(p.onshot).toHaveBeenCalledTimes(1);
    await expect.element(page.getByText('Screenshot · Ctrl+Alt+S')).toBeInTheDocument();
  });
  it('an emulator game says it keeps the shot with the game', async () => {
    await render(GhostBar, { props: props({ storesShots: true }) });
    await expect.element(page.getByText('Screenshot · kept with the game · Ctrl+Alt+S')).toBeInTheDocument();
  });
});

describe('Show Steam', () => {
  it('is there only on a stream without Big Picture, and names where it goes', async () => {
    const p = props();
    const r = await render(GhostBar, { props: p });
    expect(page.getByRole('button', { name: 'Show Steam' }).query()).toBeNull();
    const onview = vi.fn();
    await r.rerender({ ...p, onview, steamShown: false });
    (page.getByRole('button', { name: 'Show Steam' }).element() as HTMLElement).click();
    await r.rerender({ ...p, onview, steamShown: true });
    (page.getByRole('button', { name: 'Back to game' }).element() as HTMLElement).click();
    expect(onview.mock.calls).toEqual([['steam'], ['game']]);
  });
});

describe('quality label', () => {
  it('the tip and the menu show the size the stream runs at', async () => {
    await render(GhostBar, { props: props({ live: { width: 2560, height: 1440, fps: 60, bitrateKbps: 36000 } }) });
    await expect.element(page.getByText('Quality: Balanced · 2560×1440')).toBeInTheDocument();
    (page.getByRole('button', { name: 'Quality' }).element() as HTMLElement).click();
    await expect.element(page.getByText('2560×1440 · 60 fps · H.264 · 36 Mbps')).toBeInTheDocument();
  });
  it('without numbers from hostd it falls back to the preset name', async () => {
    await render(GhostBar, { props: props() });
    await expect.element(page.getByText('Quality: Balanced', { exact: true })).toBeInTheDocument();
  });
});

describe('mic button', () => {
  it('shows its state and calls onmic', async () => {
    const p = props();
    const r = await render(GhostBar, { props: p });
    const off = page.getByRole('button', { name: 'Turn mic on' });
    expect(off.element().getAttribute('aria-pressed')).toBe('false');
    (off.element() as HTMLElement).click();
    expect(p.onmic).toHaveBeenCalledTimes(1);
    await r.rerender({ ...p, micOn: true });
    expect(page.getByRole('button', { name: 'Turn mic off' }).element().getAttribute('aria-pressed')).toBe('true');
  });
});

describe('toast with a thumbnail', () => {
  it('shows a decorative image beside the text in the live region', async () => {
    await render(Toasts);
    toast('Saved x.png · kept with Mario', { thumb: URL.createObjectURL(new Blob([new Uint8Array([1])], { type: 'image/png' })) });
    await expect.element(page.getByText('Saved x.png · kept with Mario')).toBeInTheDocument();
    const img = document.querySelector('.toasts img.thumb') as HTMLImageElement;
    expect(img.getAttribute('alt')).toBe('');
    expect(img.src.startsWith('blob:')).toBe(true);
    expect(document.querySelector('.toasts')?.getAttribute('aria-live')).toBe('polite');
  });
});

/** A pointer event as a finger or mouse sends it (the bar is parked off screen, so no real clicks). */
const pointer = (el: Element, type: string, pointerType = 'mouse') =>
  el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType }));

describe('Esc button', () => {
  it('sends Esc down on press and up on release, by mouse or touch', async () => {
    const p = props();
    await render(GhostBar, { props: p });
    const esc = page.getByRole('button', { name: 'Send Esc' }).element();
    for (const kind of ['mouse', 'touch']) {
      pointer(esc, 'pointerdown', kind);
      expect(p.onkey).toHaveBeenLastCalledWith('Escape', true, 0);
      pointer(esc, 'pointerup', kind);
      expect(p.onkey).toHaveBeenLastCalledWith('Escape', false, 0);
    }
    expect(p.onkey).toHaveBeenCalledTimes(4);
  });
  it('a click after the pointer press sends nothing more; Enter on the focused button is one tap', async () => {
    const p = props();
    await render(GhostBar, { props: p });
    const esc = page.getByRole('button', { name: 'Send Esc' }).element() as HTMLElement;
    pointer(esc, 'pointerdown');
    pointer(esc, 'pointerup');
    esc.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
    expect(p.onkey).toHaveBeenCalledTimes(2);
    esc.focus();
    await userEvent.keyboard('{Enter}');
    expect(p.onkey.mock.calls.slice(2)).toEqual([
      ['Escape', true, 0],
      ['Escape', false, 0],
    ]);
  });
  it('a pointer cancel (the touch turned into a scroll) still lets go', async () => {
    const p = props();
    await render(GhostBar, { props: p });
    const esc = page.getByRole('button', { name: 'Send Esc' }).element();
    pointer(esc, 'pointerdown', 'touch');
    pointer(esc, 'pointercancel', 'touch');
    expect(p.onkey.mock.calls).toEqual([
      ['Escape', true, 0],
      ['Escape', false, 0],
    ]);
  });
  it('the capture tip says how to get the mouse back', async () => {
    await render(GhostBar, { props: props() });
    await expect.element(page.getByText('Capture keyboard and mouse · hold Esc to release')).toBeInTheDocument();
  });
});

describe('on-screen keys', () => {
  const open = async (p = props()) => {
    const r = await render(GhostBar, { props: p });
    (page.getByRole('button', { name: 'On-screen keys' }).element() as HTMLElement).click();
    await expect.element(page.getByRole('dialog', { name: 'On-screen keys' })).toBeInTheDocument();
    return { p, r };
  };
  const key = (name: string) => page.getByRole('button', { name, exact: true }).element();

  it('F5 and the arrows send down and up; Ctrl is sticky for the next key', async () => {
    const { p } = await open();
    pointer(key('F5'), 'pointerdown', 'touch');
    pointer(key('F5'), 'pointerup', 'touch');
    (page.getByRole('button', { name: 'All keys' }).element() as HTMLElement).click();
    await expect.element(page.getByRole('button', { name: 'Ctrl (ControlLeft)' })).toBeInTheDocument();
    const ctrl = key('Ctrl (ControlLeft)');
    pointer(ctrl, 'pointerdown');
    pointer(ctrl, 'pointerup');
    await expect.element(page.getByRole('button', { name: 'Ctrl (ControlLeft)' })).toHaveAttribute('aria-pressed', 'true');
    pointer(key('C (KeyC)'), 'pointerdown');
    pointer(key('C (KeyC)'), 'pointerup');
    expect(p.onkey.mock.calls).toEqual([
      ['F5', true, 0],
      ['F5', false, 0],
      ['ControlLeft', true, 2],
      ['KeyC', true, 2],
      ['KeyC', false, 2],
      ['ControlLeft', false, 0],
    ]);
  });

  it('closing the panel lets go of a held modifier', async () => {
    const { p } = await open();
    (page.getByRole('button', { name: 'All keys' }).element() as HTMLElement).click();
    await expect.element(page.getByRole('button', { name: 'Shift (ShiftLeft)' })).toBeInTheDocument();
    pointer(key('Shift (ShiftLeft)'), 'pointerdown');
    (page.getByRole('button', { name: 'Close' }).element() as HTMLElement).click();
    await expect.element(page.getByRole('dialog', { name: 'On-screen keys' })).not.toBeInTheDocument();
    expect(p.onkey.mock.calls).toEqual([
      ['ShiftLeft', true, 1],
      ['ShiftLeft', false, 0],
    ]);
  });

  it('opens from the page (controller chord) through keysOpen', async () => {
    const p = props();
    const r = await render(GhostBar, { props: p });
    expect(document.querySelector('[aria-label="On-screen keys"][role="dialog"]')).toBeNull();
    await r.rerender({ ...p, keysOpen: true });
    await expect.element(page.getByRole('dialog', { name: 'On-screen keys' })).toBeInTheDocument();
    expect(page.getByRole('button', { name: 'On-screen keys' }).element().getAttribute('aria-expanded')).toBe('true');
  });
});
