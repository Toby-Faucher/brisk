// The 8BitDo Ultimate 2's extra buttons and battery, over WebHID. The Gamepad API (gamepad.ts) stays in charge of every
// normal button, the sticks and rumble, and knows nothing of this: an extra button is never part of what a game gets.
//
// The pad is open only while someone listens (the Stream page, the controller test). It may send 1000 reports a second,
// so a report that says nothing new costs a few byte reads and stops there.
import { writable } from 'svelte/store';
import { battery, batteryByte, EXTRAS, heldOf, PRODUCT, reportLength, VENDOR, type Battery, type Extra } from './pad8bitdo';

/** What an extra button can do on the stream. Stopping the stream is left out: a paddle is easily pressed by accident. */
export const EXTRA_ACTIONS = [
  ['none', 'Nothing'],
  ['menu', 'Stream menu'],
  ['keys', 'On-screen keys'],
  ['stats', 'Stats'],
  ['shot', 'Screenshot'],
  ['replay', 'Save replay'],
  ['mute', 'Mute or unmute'],
  ['mic', 'Mic on or off'],
  ['fullscreen', 'Fullscreen'],
] as const;
export type ExtraAction = (typeof EXTRA_ACTIONS)[number][0];
export type ExtraActions = Record<Extra, ExtraAction>;
/** The paddles sit under the fingers that hold the pad, so they start with nothing. */
export const DEFAULT_ACTIONS: ExtraActions = { L4: 'menu', R4: 'stats', PL: 'none', PR: 'none' };

/** Saved actions, with the default for whatever is missing or unknown. */
export function readActions(v: unknown): ExtraActions {
  const saved = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>;
  const ok = (a: unknown): a is ExtraAction => EXTRA_ACTIONS.some(([id]) => id === a);
  return Object.fromEntries(EXTRAS.map((e) => [e, ok(saved[e]) ? saved[e] : DEFAULT_ACTIONS[e]])) as ExtraActions;
}

/** The parts of WebHID used here (TypeScript has no types for it; tests pass plain EventTargets). */
export interface HidDevice extends EventTarget {
  readonly vendorId: number;
  readonly productId: number;
  readonly opened: boolean;
  readonly collections: readonly { usagePage?: number; usage?: number }[];
  open(): Promise<void>;
  close(): Promise<void>;
}
export interface Hid extends EventTarget {
  getDevices(): Promise<HidDevice[]>;
  requestDevice(o: { filters: { vendorId: number; productId: number }[] }): Promise<HidDevice[]>;
}
type ReportEvent = Event & { reportId: number; data: DataView };

/** `off`: nobody listens. `absent`: no such pad here, or this page may not use it. `blocked`: it would not open.
 *  `waiting`: open, no report understood yet. */
export type Link = 'off' | 'absent' | 'blocked' | 'waiting' | 'live';
export type ExtrasState = {
  link: Link;
  /** Bit n: EXTRAS[n] is down. */
  held: number;
  battery: Battery | null;
  /** The newest kind of report's length in bytes, its id included; 0 before the first. */
  length: number;
  /** No report for a while: the pad sleeps or is out of reach. */
  quiet: boolean;
};
const OFF: ExtrasState = { link: 'off', held: 0, battery: null, length: 0, quiet: false };

export const QUIET_MS = 30_000;
const LOOK_MS = 5000;

/** One open pad. `known`: `length` is of a report `heldOf` understands. */
type Pad = { held: number; battery: number; length: number; known: boolean; heard: number; quiet: boolean; gone: AbortController };

const isPad = (d: HidDevice) => d.vendorId === VENDOR && d.productId === PRODUCT;
/** The pad's gamepad interface; when none says it is one, all of them. */
function interfaces(all: HidDevice[]) {
  const ours = all.filter(isPad);
  const pads = ours.filter((d) => d.collections.some((c) => c.usagePage === 1 && (c.usage === 4 || c.usage === 5)));
  return pads.length ? pads : ours;
}

export class PadExtras {
  readonly state = writable<ExtrasState>(OFF);
  private users = 0;
  private listeners = new Set<(e: Extra) => void>();
  private pads = new Map<HidDevice, Pad>();
  private blocked = false;
  private queue: Promise<void> = Promise.resolve();
  private timer: ReturnType<typeof setInterval> | undefined;
  private watching = false;

  constructor(private hid: () => Hid | undefined) {}

  /** Opens the pad for as long as someone listens. `onpress` hears each press once, when the button goes down. */
  start(onpress: (e: Extra) => void = () => {}): () => void {
    const mine = (e: Extra) => onpress(e);
    this.listeners.add(mine);
    this.users++;
    void this.sync();
    return () => {
      if (!this.listeners.delete(mine)) return;
      this.users--;
      void this.sync();
    };
  }

  /** Asks for the pad, unless this page may use it already. Call it in a click. False: nothing was picked. */
  async allow(): Promise<boolean> {
    const hid = this.hid();
    if (!hid) return false;
    if (!(await hid.getDevices()).some(isPad)) await hid.requestDevice({ filters: [{ vendorId: VENDOR, productId: PRODUCT }] });
    const ok = (await hid.getDevices()).some(isPad);
    await this.sync();
    return ok;
  }

  /** Opens and closes pads until they match who is listening and what is plugged in. One at a time: a pad that is still
   *  closing cannot be opened. */
  private sync(): Promise<void> {
    this.queue = this.queue.then(() => this.match()).catch(() => {});
    return this.queue;
  }

  private async match() {
    const hid = this.hid();
    if (!hid) return;
    if (!this.watching) {
      this.watching = true;
      hid.addEventListener('connect', () => void this.sync());
      hid.addEventListener('disconnect', (e) => this.drop((e as Event & { device: HidDevice }).device));
    }
    const want = this.users ? interfaces(await hid.getDevices()) : [];
    this.blocked = false;
    for (const d of [...this.pads.keys()]) {
      if (want.includes(d)) continue;
      this.drop(d);
      await d.close().catch(() => {});
    }
    for (const d of want) if (!this.pads.has(d)) await this.open(d);
    clearInterval(this.timer);
    this.timer = this.pads.size ? setInterval(() => this.look(), LOOK_MS) : undefined;
    this.publish();
  }

  private async open(d: HidDevice) {
    const gone = new AbortController();
    const p: Pad = { held: 0, battery: -1, length: 0, known: false, heard: performance.now(), quiet: false, gone };
    this.pads.set(d, p);
    d.addEventListener('inputreport', (e) => this.report(p, e as ReportEvent), { signal: gone.signal });
    try {
      if (!d.opened) await d.open();
    } catch {
      this.blocked = !gone.signal.aborted; // unplugged meanwhile is not blocked
      this.drop(d);
    }
  }

  /** The pad is gone. What was held is forgotten; nothing is left to let go of, since only a press does anything. */
  private drop(d: HidDevice) {
    const p = this.pads.get(d);
    if (!p) return;
    p.gone.abort();
    this.pads.delete(d);
    this.publish();
  }

  private report(p: Pad, { reportId, data }: ReportEvent) {
    p.heard = performance.now();
    const length = reportLength(reportId, data);
    const held = heldOf(reportId, data);
    if (held < 0) {
      // not ours to read: only its length is kept, for the controller test
      if (!p.known && length > p.length) (p.length = length), this.publish();
      return;
    }
    if (p.known && length < p.length) return; // cut short
    const byte = batteryByte(reportId, data);
    if (held === p.held && byte === p.battery && p.known && length === p.length && !p.quiet) return;
    // What is down in the first report was pressed before this page listened (a reload, another page).
    const down = p.known ? held & ~p.held : 0;
    Object.assign(p, { held, battery: byte, length, known: true, quiet: false });
    this.publish();
    EXTRAS.forEach((e, i) => {
      if (down & (1 << i)) for (const f of [...this.listeners]) f(e);
    });
  }

  private look() {
    for (const p of this.pads.values()) p.quiet = performance.now() - p.heard > QUIET_MS;
    this.publish();
  }

  private last = OFF;
  private publish() {
    const pads = [...this.pads.values()];
    const p = pads.find((x) => x.known) ?? pads.find((x) => x.length) ?? pads[0];
    const awake = pads.filter((x) => !x.quiet);
    const next: ExtrasState = {
      link: !this.users ? 'off' : p ? (p.known ? 'live' : 'waiting') : this.blocked ? 'blocked' : 'absent',
      held: awake.reduce((m, x) => m | x.held, 0),
      battery: p && !p.quiet ? battery(p.battery) : null,
      length: p?.length ?? 0,
      quiet: !!p?.quiet,
    };
    if (JSON.stringify(next) === JSON.stringify(this.last)) return;
    this.last = next;
    this.state.set(next);
  }
}

const hidOf = () => (typeof navigator === 'undefined' ? undefined : (navigator as Navigator & { hid?: Hid }).hid);
/** The page's one reader. */
export const padExtras = new PadExtras(hidOf);
/** WebHID is here, on a computer. A phone is not offered this. */
export const extrasSupported = () => !!hidOf() && !/Android|iPhone|iPad|Mobile/i.test(navigator.userAgent);
