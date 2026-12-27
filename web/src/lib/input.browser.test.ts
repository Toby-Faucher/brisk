// Real focus and key events: a key held while the page, not Pointer Lock, has the keyboard.
import { afterEach, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { attach, InputSender, keyFrame } from './input';

afterEach(() => document.body.replaceChildren());

it('a click on a page button while a key is held sends its key-up', async () => {
  const canvas = document.body.appendChild(document.createElement('canvas'));
  const button = document.body.appendChild(document.createElement('button'));
  button.textContent = 'Quality';
  canvas.tabIndex = 0;
  const out: number[][] = [];
  let end = () => {};
  attach(new InputSender((f) => (out.push([...f]), true)), { canvas, doc: document, win: window }, new Promise<void>((r) => (end = r)));
  canvas.focus();
  await userEvent.keyboard('{w>}'); // down, not up
  expect(out).toEqual([[...keyFrame(0x57, true, 0)]]);
  await userEvent.click(button);
  await userEvent.keyboard('{/w}');
  expect(out.filter((f) => f.length === 5)).toEqual([[...keyFrame(0x57, true, 0)], [...keyFrame(0x57, false, 0)]]);
  end();
});
