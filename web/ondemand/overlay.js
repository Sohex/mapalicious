// The land tint over the map: a second pass, with the shader, the view and what
// else is bound of whichever projection is drawn.

// `tail` is tints.wgsl followed by overlay.wgsl. What the viewer's renderer
// gives as the `parts` of a map goes before it.
export function createOverlay(device, format, tail) {
  const over = { srcFactor: 'one', dstFactor: 'one-minus-src-alpha' };
  const around = device.createSampler(
    { addressModeU: 'repeat', magFilter: 'linear', minFilter: 'linear' });
  // A pipeline for each map's shader, and what each map made ready binds.
  const pipelines = new Map(), ready = new WeakMap();
  let texture = null;

  function pipeline(code) {
    let made = pipelines.get(code);
    if (!made) {
      const module = device.createShaderModule({ code: code + tail });
      made = device.createRenderPipelineAsync({
        layout: 'auto',
        vertex: { module, entryPoint: 'whole' },
        fragment: {
          module,
          entryPoint: 'tint',
          targets: [{ format, blend: { color: over, alpha: over } }],
        },
      });
      pipelines.set(code, made);
    }
    return made;
  }

  // Makes ready to draw over the map these are the parts of.
  async function use({ code, own, uniform }) {
    if (!ready.has(own)) ready.set(own, { pipeline: await pipeline(code), uniform });
  }

  // `grey` is a byte a pixel, 255 for land.
  function set(grey, width, height) {
    // A mask larger than a texture may be is thinned to every nth pixel.
    const nth = Math.ceil(Math.max(width, height) / device.limits.maxTextureDimension2D);
    const size = [Math.floor(width / nth), Math.floor(height / nth)];
    let data = grey;
    if (nth > 1) {
      data = new Uint8Array(size[0] * size[1]);
      for (let y = 0; y < size[1]; y++) {
        for (let x = 0; x < size[0]; x++) data[y * size[0] + x] = grey[y * nth * width + x * nth];
      }
    }
    texture?.destroy();
    texture = device.createTexture({
      size, format: 'r8unorm', usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
    });
    device.queue.writeTexture({ texture }, data, { bytesPerRow: size[0] }, size);
  }

  // Draws over `target`, if the map of these parts has been made ready.
  function draw(target, { own }) {
    const made = ready.get(own);
    if (!made || !texture) return;
    const group = device.createBindGroup({
      layout: made.pipeline.getBindGroupLayout(0),
      entries: Object.entries(
        { ...own, 1: { buffer: made.uniform }, 7: texture.createView(), 8: around })
        .map(([binding, resource]) => ({ binding: +binding, resource })),
    });
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginRenderPass(
      { colorAttachments: [{ view: target, loadOp: 'load', storeOp: 'store' }] });
    pass.setPipeline(made.pipeline);
    pass.setBindGroup(0, group);
    pass.draw(3);
    pass.end();
    device.queue.submit([encoder.finish()]);
  }

  return { use, set, draw, destroy: () => texture?.destroy() };
}
