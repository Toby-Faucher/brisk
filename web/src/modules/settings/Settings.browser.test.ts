import { describe, expect, it, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import Settings from './Settings.svelte';

describe('Match my display', () => {
  it('is on by default, names the size in use, and goes back to 1080p when switched off', async () => {
    localStorage.removeItem('brisk.settings');
    history.replaceState(null, '', '#streaming');
    await render(Settings);
    const box = page.getByRole('checkbox', { name: /Match my display/ });
    await expect.element(box).toBeChecked();
    const w = Math.round((screen.width * devicePixelRatio) / 2) * 2;
    const h = Math.round((screen.height * devicePixelRatio) / 2) * 2;
    const note = page.getByTestId('match-note');
    const text = () => note.element().textContent ?? '';
    await expect.poll(text).toContain(`New streams run at ${w}×${h} (this display), Automatic at up to`);
    await userEvent.click(box);
    await expect.poll(text).toContain('New streams run at 1920×1080, Automatic at up to 20 Mbps.');
    expect(JSON.parse(localStorage.getItem('brisk.settings') ?? '{}').matchDisplay).toBe(false);
    localStorage.removeItem('brisk.settings');
  });
});

describe('Mode', () => {
  const saved = () => JSON.parse(localStorage.getItem('brisk.settings') ?? '{}');
  it('presses nothing while another style is on; picking one switches to Bento in that mode and saves it', async () => {
    localStorage.removeItem('brisk.settings');
    history.replaceState(null, '', '#general');
    await render(Settings);
    const mode = (name: string) => page.getByRole('button', { name, exact: true });
    for (const name of ['Light', 'Dark', 'Match my computer']) await expect.element(mode(name)).toHaveAttribute('aria-pressed', 'false');
    await expect.element(page.getByText('Light and dark come with the Bento style.', { exact: false })).toBeVisible();

    await userEvent.click(mode('Dark'));
    await expect.element(mode('Dark')).toHaveAttribute('aria-pressed', 'true');
    expect(saved()).toMatchObject({ ui: 'bento', mode: 'dark' });
    await expect.element(page.getByRole('button', { name: 'Bento', exact: true })).toHaveAttribute('aria-pressed', 'true');
    await expect.element(page.getByText('Light and dark come with the Bento style.', { exact: false })).not.toBeInTheDocument();

    await userEvent.click(mode('Match my computer'));
    expect(saved()).toMatchObject({ ui: 'bento', mode: 'system' });
    // another style leaves the choice as it is, for the next time Bento is on
    await userEvent.click(page.getByRole('button', { name: 'Aqua glass', exact: true }));
    expect(saved()).toMatchObject({ ui: 'aqua', mode: 'system' });
    await userEvent.click(page.getByRole('button', { name: 'Reset to defaults' }));
    expect(saved()).toMatchObject({ ui: 'brisk', mode: 'light' });
    localStorage.removeItem('brisk.settings');
  });
});

describe('Settings tabs', () => {
  it('arrow keys, Home and End move the tab and write the hash', async () => {
    history.replaceState(null, '', '#general');
    await render(Settings);
    const tab = (name: string) => page.getByRole('tab', { name });
    await expect.element(tab('General')).toHaveAttribute('aria-selected', 'true');
    await userEvent.click(tab('General'));

    const steps: [string, string, string][] = [
      ['{ArrowRight}', 'Streaming', '#streaming'],
      ['{ArrowRight}', 'Controller', '#controller'],
      ['{ArrowRight}', 'Emulators', '#emulators'],
      ['{ArrowRight}', 'Launch', '#launch'],
      ['{ArrowLeft}', 'Emulators', '#emulators'],
      ['{ArrowLeft}', 'Controller', '#controller'],
      ['{ArrowLeft}', 'Streaming', '#streaming'],
      ['{End}', 'About', '#about'],
      ['{Home}', 'General', '#general'],
    ];
    for (const [key, name, hash] of steps) {
      await userEvent.keyboard(key);
      await expect.element(tab(name)).toHaveAttribute('aria-selected', 'true');
      await expect.element(tab(name)).toHaveFocus();
      expect(location.hash, key).toBe(hash);
    }
  });

  it('#emulators/dolphin/folders shows the Games folders section with the scan button', async () => {
    history.replaceState(null, '', '#emulators/dolphin/folders');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'Games folders' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('button', { name: 'Scan games folder' })).toBeInTheDocument();
    await expect.element(page.getByText(/Removing a game from the Library never deletes its file/)).toBeInTheDocument();
  });

  it('#emulators/melonds/folders shows melonDS with its Controllers tab', async () => {
    history.replaceState(null, '', '#emulators/melonds/folders');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'melonDS' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('tab', { name: 'Games folders' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('button', { name: 'Scan games folder' })).toBeInTheDocument();
    await expect.element(page.getByRole('tab', { name: 'Controllers' })).toBeInTheDocument();
  });

  it('#emulators/melonds/controllers shows the DS mapping', async () => {
    const { api } = await import('../../state/api');
    const fx = (await import('../../../../crates/brisk-hostd/tests/fixtures/controls/v2-ds-get.json')).default;
    const c = vi.spyOn(api, 'emulatorControls').mockResolvedValue(fx as never);
    history.replaceState(null, '', '#emulators/melonds/controllers');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'melonDS' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('tab', { name: 'Controllers' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('heading', { name: 'melonDS' })).toBeInTheDocument();
    await expect.element(page.getByText(/shared by every melonDS game/)).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Select', exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Select, bound to Back. Press Enter to change.' })).toBeInTheDocument();
    expect(page.getByRole('radiogroup', { name: 'Controller type' }).elements()).toHaveLength(0);
    expect(c).toHaveBeenCalledWith('ds');
    expect(c).not.toHaveBeenCalledWith('classic');
    vi.restoreAllMocks();
  });

  it('#emulators/pcsx2/controllers shows the PS2 mapping, with no dead zone slider', async () => {
    const { api } = await import('../../state/api');
    const fx = (await import('../../../../crates/brisk-hostd/tests/fixtures/controls/v2-ps2-get.json')).default;
    const c = vi.spyOn(api, 'emulatorControls').mockResolvedValue(fx as never);
    history.replaceState(null, '', '#emulators/pcsx2/controllers');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'PCSX2' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByText(/PCSX2 has one dead zone for both sticks/)).toBeInTheDocument();
    await page.getByRole('button', { name: 'Left stick, bound to Left stick. Press Enter to change.' }).click();
    expect(document.getElementById('em-dz')).toBeNull();
    expect(c).toHaveBeenCalledWith('ps2');
    vi.restoreAllMocks();
  });

  it('#emulators/rpcs3/controllers shows the PS3 mapping', async () => {
    const { api } = await import('../../state/api');
    const fx = (await import('../../../../crates/brisk-hostd/tests/fixtures/controls/v2-ps3-get.json')).default;
    const c = vi.spyOn(api, 'emulatorControls').mockResolvedValue(fx as never);
    history.replaceState(null, '', '#emulators/rpcs3/controllers');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'RPCS3' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByText('L3 and R3 stay on the stick clicks.')).toBeInTheDocument();
    await expect.element(page.getByRole('button', { name: 'Cross, bound to A. Press Enter to change.' })).toBeInTheDocument();
    expect(c).toHaveBeenCalledWith('ps3');
    expect(c).not.toHaveBeenCalledWith('classic');
    vi.restoreAllMocks();
  });

  const mock = async () => {
    const { api } = await import('../../state/api');
    const fx = (await import('../../../../crates/brisk-hostd/tests/fixtures/controls/v2-classic-get.json')).default;
    return vi.spyOn(api, 'emulatorControls').mockResolvedValue(fx as never);
  };

  it('the Controller tab keeps the tester and points to Emulators, with no mapping card', async () => {
    history.replaceState(null, '', '#controller');
    await render(Settings);
    await expect.element(page.getByRole('link', { name: 'Emulators' })).toHaveAttribute('href', '#emulators/dolphin/controllers');
    expect(page.getByRole('heading', { name: 'Emulator mappings' }).elements()).toHaveLength(0);
  });

  it('#emulators/dolphin/controllers opens the pickers and the mappings card, and focuses it', async () => {
    await mock();
    history.replaceState(null, '', '#emulators/dolphin/controllers');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'Emulators' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('tab', { name: 'Dolphin' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('tab', { name: 'Controllers' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('tab', { name: 'Launch options' })).toBeInTheDocument();
    expect(page.getByRole('tab', { name: 'Metadata' }).elements()).toHaveLength(0); // planned sections stay hidden
    await expect.element(page.getByRole('heading', { name: 'Emulator mappings' })).toBeInTheDocument();
    await expect.poll(() => document.activeElement?.id).toBe('em-h');
    vi.restoreAllMocks();
  });

  it('the old #controller/dolphin link is rewritten and opens the Emulators tab', async () => {
    await mock();
    history.replaceState(null, '', '#controller/dolphin');
    await render(Settings);
    expect(location.hash).toBe('#emulators/dolphin/controllers');
    await expect.element(page.getByRole('tab', { name: 'Emulators' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByRole('heading', { name: 'Emulator mappings' })).toBeInTheDocument();
    vi.restoreAllMocks();
  });

  it('bare #emulators shows Dolphin Controllers; a 404 shows the empty message', async () => {
    const { api, ApiError } = await import('../../state/api');
    vi.spyOn(api, 'emulatorControls').mockRejectedValue(new ApiError('no dolphin', 404));
    history.replaceState(null, '', '#emulators');
    await render(Settings);
    await expect.element(page.getByRole('tab', { name: 'Controllers' })).toHaveAttribute('aria-selected', 'true');
    await expect.element(page.getByText(/No Dolphin was found/)).toBeInTheDocument();
    vi.restoreAllMocks();
  });
});
