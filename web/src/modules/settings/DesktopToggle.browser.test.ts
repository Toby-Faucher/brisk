import { afterEach, describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { ApiError, api, type PlayInfo } from '../../state/api';
import Toasts from '../../shell/Toasts.svelte';
import DesktopToggle from './DesktopToggle.svelte';

const info = (desktop: boolean): PlayInfo => ({ desktop, live: false, steamShown: false, game: null, error: null });
const box = () => page.getByRole('checkbox', { name: /Play without Big Picture/ });
afterEach(() => vi.restoreAllMocks());

describe('Play without Big Picture', () => {
  it('shows what the machine has, and turns on and off', async () => {
    vi.spyOn(api, 'play').mockResolvedValue(info(false));
    const put = vi.spyOn(api, 'putDesktop').mockImplementation(async (on) => info(on));
    await render(DesktopToggle);
    await expect.element(box()).toBeEnabled();
    await expect.element(box()).not.toBeChecked();
    await box().click();
    await expect.element(box()).toBeChecked();
    await expect.element(box()).toBeEnabled();
    await box().click();
    await expect.element(box()).not.toBeChecked();
    expect(put.mock.calls).toEqual([[true], [false]]);
  });

  it('goes back when the machine does not take it, and says so', async () => {
    vi.spyOn(api, 'play').mockResolvedValue(info(false));
    vi.spyOn(api, 'putDesktop').mockRejectedValue(new Error('the disk is full'));
    await render(Toasts);
    await render(DesktopToggle);
    await expect.element(box()).toBeEnabled();
    await box().click();
    await expect.element(page.getByText('Could not change it: the disk is full')).toBeInTheDocument();
    await expect.element(box()).not.toBeChecked();
  });

  it('an old hostd cannot do it', async () => {
    vi.spyOn(api, 'play').mockRejectedValue(new ApiError('404 Not Found', 404));
    await render(DesktopToggle);
    await expect.element(page.getByText(/is too old for this/)).toBeInTheDocument();
    await expect.element(box()).toBeDisabled();
  });

  it('a machine that does not answer can be asked again', async () => {
    const play = vi.spyOn(api, 'play').mockRejectedValueOnce(new Error('asleep')).mockResolvedValue(info(true));
    await render(DesktopToggle);
    await expect.element(page.getByText(/: asleep/)).toBeVisible();
    await expect.element(box()).toBeDisabled();
    await page.getByRole('button', { name: 'Try again' }).click();
    await expect.element(box()).toBeChecked();
    expect(play).toHaveBeenCalledTimes(2);
  });
});
