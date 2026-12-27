// A made-up WebHID with a made-up 8BitDo Ultimate 2: its reports are laid out as SDL's driver reads them. No real pad.
import { PRODUCT, VENDOR, type Extra } from '../lib/pad8bitdo';
import type { Hid, HidDevice } from '../lib/padextras';

type Of = { length?: number; id?: number; battery?: number; charging?: boolean };
/** A report as it comes over USB, id first. `length` 34: firmware 1.03 or newer (id 4), 12: older (id 3). */
export function padReport(held: Extra[] = [], { length = 34, id, battery = 82, charging = false }: Of = {}): Uint8Array {
  const r = new Uint8Array(length);
  const put = (at: number, v: number) => at < length && (r[at] = v);
  put(0, id ?? (length >= 34 ? 4 : 3));
  put(1, 0x0f); // the d-pad at rest
  for (const at of [2, 3, 4, 5]) put(at, 0x7f); // sticks centred
  put(8, (held.includes('PL') ? 0x20 : 0) | (held.includes('PR') ? 0x04 : 0));
  put(10, (held.includes('L4') ? 0x01 : 0) | (held.includes('R4') ? 0x02 : 0));
  if (length >= 34) put(14, battery | (charging ? 0x80 : 0));
  return r;
}

export class FakePad extends EventTarget implements HidDevice {
  opened = false;
  opens = 0;
  refuse = false;
  constructor(
    public vendorId = VENDOR,
    public productId = PRODUCT,
    public collections: { usagePage: number; usage: number }[] = [{ usagePage: 1, usage: 5 }],
  ) {
    super();
  }
  async open() {
    if (this.refuse) throw new DOMException('Failed to open the device.', 'NotAllowedError');
    if (this.opened) throw new DOMException('The device is already open.', 'InvalidStateError');
    this.opened = true;
    this.opens++;
  }
  async close() {
    this.opened = false;
  }
  /** Raw bytes, id first, as the browser hands them on: the id apart, the rest in a view that does not start at 0. */
  send(raw: Uint8Array) {
    if (!this.opened) return;
    const buf = new Uint8Array(raw.length + 3);
    buf.set(raw, 3);
    const ev = Object.assign(new Event('inputreport'), { reportId: raw[0] ?? 0, data: new DataView(buf.buffer, raw.length ? 4 : 3) });
    this.dispatchEvent(ev);
  }
  hold(...held: Extra[]) {
    this.send(padReport(held));
  }
}

export class FakeHid extends EventTarget implements Hid {
  /** Pads this page may use. */
  allowed: FakePad[] = [];
  /** Pads the browser's list would show; asking picks them all. */
  offered: FakePad[] = [];
  asked = 0;
  async getDevices() {
    return [...this.allowed];
  }
  async requestDevice() {
    this.asked++;
    this.allowed.push(...this.offered);
    return this.offered;
  }
  plug(p: FakePad) {
    this.allowed.push(p);
    this.dispatchEvent(Object.assign(new Event('connect'), { device: p }));
  }
  unplug(p: FakePad) {
    this.allowed = this.allowed.filter((x) => x !== p);
    p.opened = false;
    this.dispatchEvent(Object.assign(new Event('disconnect'), { device: p }));
  }
}
