import { describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import KeysPanel from './KeysPanel.svelte';
import { PAD, type PadView } from '../../lib/padnav';

/** One fake controller whose buttons the test presses; the panel polls it every frame. */
function fakePad() {
  const pressed = new Set<number>();
  const view = (): PadView => ({ buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.has(i) })), axes: [0, 0, 0, 0] });
  const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  return {
    pads: () => [view()],
    async tap(b: number) {
      pressed.add(b);
      await frames();
      pressed.delete(b);
      await frames();
    },
    async hold(b: number) {
      pressed.add(b);
      await frames();
    },
    async letGo(b: number) {
      pressed.delete(b);
      await frames();
    },
  };
}

describe('KeysPanel with a controller', () => {
  it('the d-pad moves the focus, A holds the key, B closes', async () => {
    const pad = fakePad();
    const send = vi.fn();
    const onclose = vi.fn();
    await render(KeysPanel, { props: { send, onclose, pads: pad.pads } });
    await expect.element(page.getByRole('button', { name: 'Esc (Escape)' })).toHaveFocus();
    await pad.tap(PAD.RIGHT);
    await expect.element(page.getByRole('button', { name: 'Tab' })).toHaveFocus();
    await pad.tap(PAD.DOWN);
    await expect.element(page.getByRole('button', { name: '↑ (ArrowUp)' })).toHaveFocus();
    await pad.hold(PAD.A);
    expect(send.mock.calls).toEqual([['ArrowUp', true, 0]]);
    await pad.letGo(PAD.A);
    expect(send.mock.calls).toEqual([
      ['ArrowUp', true, 0],
      ['ArrowUp', false, 0],
    ]);
    await pad.tap(PAD.B);
    expect(onclose).toHaveBeenCalledTimes(1);
  });

  it('A on "All keys" opens the full board', async () => {
    const pad = fakePad();
    await render(KeysPanel, { props: { send: vi.fn(), onclose: vi.fn(), pads: pad.pads } });
    await pad.tap(PAD.UP); // wraps to the last row: All keys, Close
    await expect.element(page.getByRole('button', { name: 'All keys' })).toHaveFocus();
    await pad.tap(PAD.A);
    await expect.element(page.getByRole('button', { name: 'Q (KeyQ)' })).toBeInTheDocument();
  });

  it('buttons held when it opens (the Back + Start chord) do nothing', async () => {
    const pressed = {
      buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: i === PAD.BACK || i === PAD.START || i === PAD.A })),
      axes: [0, 0],
    };
    const send = vi.fn();
    await render(KeysPanel, { props: { send, onclose: vi.fn(), pads: () => [pressed] } });
    await new Promise((r) => setTimeout(r, 50));
    expect(send).not.toHaveBeenCalled();
  });
});
