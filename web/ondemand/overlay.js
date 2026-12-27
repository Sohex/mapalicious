// The land tint over the map: a second pass, with the viewer's own table and
// view.

// `code` is the viewer's shader followed by tints.wgsl and overlay.wgsl.
export async function createOverlay(device, format, code, { table, uniform }) {
  const module = device.createShaderModule({ code });
  const over = { srcFactor: 'one', dstFactor: 'one-minus-src-alpha' };
  const pipeline = await device.createRenderPipelineAsync({
    layout: 'auto',
    vertex: { module, entryPoint: 'whole' },
    fragment: {
      module,
      entryPoint: 'tint',
      targets: [{ format, blend: { color: over, alpha: over } }],
    },
  });
  const around = device.createSampler(
    { addressModeU: 'repeat', magFilter: 'linear', minFilter: 'linear' });
  let texture = null, group = null;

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
    group = device.createBindGroup({
      layout: pipeline.getBindGroupLayout(0),
      entries: [table, { buffer: uniform }, texture.createView(), around]
        .map((resource, i) => ({ binding: [0, 1, 7, 8][i], resource })),
    });
  }

  function draw(target) {
    if (!group) return;
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginRenderPass(
      { colorAttachments: [{ view: target, loadOp: 'load', storeOp: 'store' }] });
    pass.setPipeline(pipeline);
    pass.setBindGroup(0, group);
    pass.draw(3);
    pass.end();
    device.queue.submit([encoder.finish()]);
  }

  return { set, draw, destroy: () => texture?.destroy() };
}
