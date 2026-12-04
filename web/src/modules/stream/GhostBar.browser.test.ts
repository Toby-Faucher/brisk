import { describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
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
  ...extra,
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
