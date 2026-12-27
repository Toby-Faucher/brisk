import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { api } from '../../state/api';
import { startMachines, type Machine } from '../../state/machines';
import History from '../history/History.svelte';
import Machines from './Machines.svelte';

let stop = () => {};
beforeEach(() => {
  // held, as while the route to a machine is not known
  vi.spyOn(api, 'sessions').mockReturnValue(new Promise(() => {}));
  vi.spyOn(api, 'games').mockReturnValue(new Promise(() => {}));
  vi.spyOn(api, 'stream').mockReturnValue(new Promise(() => {}));
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
});

// First in this file: once a hub has answered, a failed poll is no longer "never answered".
it('History and Machines say that Brisk is not answering instead of loading for ever', async () => {
  vi.spyOn(api, 'machines').mockRejectedValue(new Error('no answer'));
  stop = startMachines();
  const h = await render(History);
  await expect.element(page.getByText('Brisk is not answering')).toBeVisible();
  await h.unmount();
  await render(Machines);
  await expect.element(page.getByText('Brisk is not answering')).toBeVisible();
});

it('a machine that is off has one filled button, Start', async () => {
  const m = (id: string, state: Machine['state']): Machine =>
    ({ id, name: id, state, canPower: true, sunshine: null, host: null, url: '', rttMs: null, vm: null }) as unknown as Machine;
  vi.spyOn(api, 'machines').mockResolvedValue({ machines: [m('den', 'unreachable'), m('attic', 'off')] });
  stop = startMachines();
  await render(Machines);
  await expect.element(page.getByRole('button', { name: 'Start', exact: true })).not.toHaveClass('ghost');
  await expect.element(page.getByRole('button', { name: 'Use', exact: true })).toHaveClass('ghost');
});
