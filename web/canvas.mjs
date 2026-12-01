function isAppCanvas(canvas) {
  return canvas.parentElement?.id === "fastfill-surface";
}

export function installCanvasWorkarounds() {
  const canvases = HTMLCanvasElement.prototype;
  const getContext = canvases.getContext;
  const patchedContexts = new WeakSet();

  canvases.getContext = function (...args) {
    const context = getContext.apply(this, args);
    if (args[0] === "webgl2" && context && isAppCanvas(this)
        && !patchedContexts.has(context)) {
      patchedContexts.add(context);
      const blit = context.blitFramebuffer;
      context.blitFramebuffer = function (...bounds) {
        // wgpu's WebGL resolve and present copy the whole buffer. A scissor
        // left by a draw can otherwise retain pixels from the preceding pass.
        const scissored = this.isEnabled(this.SCISSOR_TEST);
        if (scissored) this.disable(this.SCISSOR_TEST);
        try {
          return blit.apply(this, bounds);
        } finally {
          if (scissored) this.enable(this.SCISSOR_TEST);
        }
      };
    }
    return context;
  };

  const entries = globalThis.ResizeObserverEntry?.prototype;
  if (!entries) return;
  const property = "devicePixelContentBoxSize";
  const original = Object.getOwnPropertyDescriptor(entries, property);
  if (!original?.configurable || !original.get) return;

  Object.defineProperty(entries, property, {
    ...original,
    get() {
      const measured = original.get.call(this);
      if (!isAppCanvas(this.target)) return measured;
      const css = this.contentBoxSize?.[0];
      const physical = measured[0];
      if (!css || !physical) return measured;

      // Device emulation can keep this observer size at the host DPR while
      // reporting an emulated window DPR. Winit uses both values as a pair.
      const inlineSize = Math.round(css.inlineSize * window.devicePixelRatio);
      const blockSize = Math.round(css.blockSize * window.devicePixelRatio);
      if (Math.abs(inlineSize - physical.inlineSize) <= 1
          && Math.abs(blockSize - physical.blockSize) <= 1) return measured;
      return [{ inlineSize, blockSize }];
    },
  });
}
