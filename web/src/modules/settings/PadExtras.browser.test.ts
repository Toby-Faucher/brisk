// The opt-in in Settings, on a made-up WebHID and pad (test/hid.ts).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-svelte';
import { get } from 'svelte/store';
import { DEFAULTS, settings } from '../../state/settings';
import { FakeHid, FakePad, padReport } from '../../test/hid';
import PadExtras from './PadExtras.svelte';
import { UI_IDS } from '../../themes/registry';
import '../../styles/tokens.css';
import '../../styles/base.css';
import '../../themes/index.css';

const FULL = { id: '8BitDo Ultimate 2 Wireless (STANDARD GAMEPAD Vendor: 2dc8 Product: 6012)', standard: true };
const XBOX = { id: '8BitDo Ultimate 2 Wireless (STANDARD GAMEPAD Vendor: 2dc8 Product: 310b)', standard: true };
const OTHER = { id: 'Xbox Wireless Controller (STANDARD GAMEPAD Vendor: 045e Product: 0b13)', standard: true };

// The page has one reader, which keeps its listeners on the first WebHID it sees: one fake for the whole file.
const hid = new FakeHid();
let pad: FakePad;
const button = (name: string) => page.getByRole('button', { name, exact: true });
const click = (name: string) => (button(name).element() as HTMLElement).click();
const text = (t: string | RegExp) => expect.element(page.getByText(t));

beforeEach(() => {
  settings.set({ ...DEFAULTS });
  pad = new FakePad();
  hid.allowed = [];
  hid.offered = [pad];
  hid.asked = 0;
  Object.defineProperty(navigator, 'hid', { value: hid, configurable: true });
});
afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'hid');
  delete document.documentElement.dataset.ui;
});

describe('who is offered it', () => {
  const heading = () => page.getByRole('heading', { name: 'Extra buttons and battery' }).query();
  it('not another pad, not a browser without WebHID, not a phone', async () => {
    let r = await render(PadExtras, { props: { pads: [OTHER] } });
    expect(heading()).toBeNull();
    await r.unmount();
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Linux; Android 16) Chrome/158.0.0.0 Mobile Safari/537.36');
    r = await render(PadExtras, { props: { pads: [FULL] } });
    expect(heading()).toBeNull();
    await r.unmount();
    vi.restoreAllMocks();
    Object.defineProperty(navigator, 'hid', { value: undefined, configurable: true }); // this Chrome has a real one under it
    await render(PadExtras, { props: { pads: [FULL] } });
    expect(heading()).toBeNull();
  });
});

describe('turning it on', () => {
  it('one click: the pad opens, its buttons light up and the numbers show', async () => {
    await render(PadExtras, { props: { pads: [FULL] } });
    click('Turn on');
    await text('Connected. Nothing has come from the controller yet.').toBeInTheDocument();
    expect(hid.asked).toBe(1);
    expect(get(settings).padExtras).toBe(true);
    pad.hold();
    pad.hold('PL');
    await text('Connected.').toBeInTheDocument();
    await text('Battery 82% · report 34 bytes').toBeInTheDocument();
    expect([...document.querySelectorAll('li')].map((l) => l.querySelector('.name')!.textContent)).toEqual([
      'L4',
      'R4',
      'PL, left paddle pressed',
      'PR, right paddle',
    ]);
    click('Turn off');
    await expect.element(button('Turn on')).toBeInTheDocument();
    await expect.poll(() => pad.opened).toBe(false);
  });

  it('older firmware: says what works and what needs an update', async () => {
    hid.allowed = [pad];
    settings.update((s) => ({ ...s, padExtras: true }));
    await render(PadExtras, { props: { pads: [FULL] } });
    await expect.poll(() => pad.opened).toBe(true);
    pad.send(padReport(['R4'], { length: 12 }));
    await text(/The extra buttons work\. The battery level needs firmware 1\.03/).toBeInTheDocument();
    await text('Battery not sent · report 12 bytes').toBeInTheDocument();
  });

  it('nothing picked changes nothing; in the Xbox mode it says why', async () => {
    hid.offered = [];
    const r = await render(PadExtras, { props: { pads: [FULL] } });
    click('Turn on');
    await text('No controller was picked, so nothing changed.').toBeInTheDocument();
    expect(get(settings).padExtras).toBe(false);
    await r.rerender({ pads: [XBOX] });
    click('Turn on');
    await text(/is in its Xbox mode/).toBeInTheDocument();
  });

  it('a browser that says no is told in words', async () => {
    vi.spyOn(hid, 'requestDevice').mockRejectedValue(new Error('not here'));
    await render(PadExtras, { props: { pads: [FULL] } });
    click('Turn on');
    await text('The browser said no: not here').toBeInTheDocument();
  });

  it('unplugged and forgotten: Connect asks again', async () => {
    hid.allowed = [pad];
    settings.update((s) => ({ ...s, padExtras: true }));
    await render(PadExtras, { props: { pads: [FULL] } });
    await expect.poll(() => pad.opened).toBe(true);
    hid.unplug(pad);
    await text(/^Not connected\./).toBeInTheDocument();
    click('Connect');
    await text('Connected. Nothing has come from the controller yet.').toBeInTheDocument();
    expect(hid.asked).toBe(1);
  });
});

it('an action is picked per button and saved', async () => {
  settings.update((s) => ({ ...s, padExtras: true }));
  await render(PadExtras, { props: { pads: [FULL] } });
  await page.getByLabelText('PR, right paddle does').click();
  await page.getByRole('option', { name: 'Screenshot' }).click();
  expect(get(settings).padActions).toEqual({ L4: 'menu', R4: 'stats', PL: 'none', PR: 'shot' });
});

it('a mode Chrome has no layout for is said out loud', async () => {
  await render(PadExtras, { props: { pads: [{ ...FULL, standard: false }] } });
  await text(/normal buttons do not reach a game/).toBeInTheDocument();
});

it.each(UI_IDS)('fits a narrow window, %s', async (ui) => {
  document.documentElement.dataset.ui = ui;
  settings.update((s) => ({ ...s, padExtras: true }));
  await page.viewport(360, 800);
  await render(PadExtras, { props: { pads: [FULL] } });
  await expect.element(button('Turn off')).toBeInTheDocument();
  expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(innerWidth);
  await page.viewport(1280, 800);
});
