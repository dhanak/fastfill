import assert from "node:assert/strict";
import { test } from "node:test";
import { installCanvasWorkarounds } from "./canvas.mjs";

class Canvas {
  constructor(host, context) {
    this.parentElement = { id: host };
    this.context = context;
  }

  getContext() {
    return this.context;
  }
}

class ResizeEntry {
  constructor(target, physical) {
    this.target = target;
    this.contentBoxSize = [{ inlineSize: 360, blockSize: 760 }];
    this.physical = [physical];
  }

  get devicePixelContentBoxSize() {
    return this.physical;
  }
}

globalThis.HTMLCanvasElement = Canvas;
globalThis.ResizeObserverEntry = ResizeEntry;
globalThis.window = { devicePixelRatio: 4 };
installCanvasWorkarounds();

test("the app's framebuffer blit bypasses and restores scissor", () => {
  const context = {
    enabled: true,
    SCISSOR_TEST: 7,
    isEnabled(flag) {
      assert.equal(flag, this.SCISSOR_TEST);
      return this.enabled;
    },
    disable() { this.enabled = false; },
    enable() { this.enabled = true; },
    blitFramebuffer() { return this.enabled; },
  };
  const original = context.blitFramebuffer;
  const unrelated = new Canvas("camera", context);
  assert.equal(unrelated.getContext("webgl2").blitFramebuffer, original);

  const app = new Canvas("fastfill-surface", context);
  assert.equal(app.getContext("webgpu").blitFramebuffer, original);
  assert.equal(app.getContext("webgl2").blitFramebuffer(), false);
  assert.equal(context.enabled, true);
  const wrapped = context.blitFramebuffer;
  assert.equal(app.getContext("webgl2").blitFramebuffer, wrapped);
  context.enabled = false;
  assert.equal(context.blitFramebuffer(), false);
  assert.equal(context.enabled, false);
});

test("emulated DPR fixes a mismatched app canvas resize measurement", () => {
  const app = new Canvas("fastfill-surface");
  const measured = { inlineSize: 360, blockSize: 760 };
  const entry = new ResizeEntry(app, measured);
  assert.deepEqual(entry.devicePixelContentBoxSize, [
    { inlineSize: 1440, blockSize: 3040 },
  ]);

  const accurate = new ResizeEntry(app, { inlineSize: 1441, blockSize: 3040 });
  assert.equal(accurate.devicePixelContentBoxSize, accurate.physical);
  const other = new ResizeEntry(new Canvas("camera"), measured);
  assert.equal(other.devicePixelContentBoxSize, other.physical);

  window.devicePixelRatio = 2;
  assert.deepEqual(entry.devicePixelContentBoxSize, [
    { inlineSize: 720, blockSize: 1520 },
  ]);
});
