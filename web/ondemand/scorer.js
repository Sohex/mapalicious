// Scores orientations on the GPU, with score.wgsl, on the device the viewer
// draws with. The same card draws the desktop, so a batch goes as many short
// jobs, sent at once.

// Orientations to a job: about 5 ms of a small integrated card, or half as much
// again for both frames. A multiple of
// 16, so that the parts of a buffer start where one may.
export const CHUNK = 512;

// `code` is score.wgsl. `world` is the mask and the samples, as the worker
// gives them.
export async function createScorer(device, code, world, chunk = CHUNK) {
  const {
    bits, width, height, border, interior, marks, sides, banks, each, longShare, perZone,
  } = world;
  const module = device.createShaderModule({ code });
  const pipeline = await device.createComputePipelineAsync(
    { layout: 'auto', compute: { module, entryPoint: 'main' } });
  const made = [];
  const filled = (data, usage = GPUBufferUsage.STORAGE) => {
    const buffer = device.createBuffer({ size: data.byteLength, usage: usage | GPUBufferUsage.COPY_DST });
    device.queue.writeBuffer(buffer, 0, data);
    return buffer;
  };
  device.pushErrorScope('out-of-memory');
  // The shader's World. Its last number is set for each batch.
  const about = Uint32Array.of(width, height, each, 0, 0, 0, 0, 0, 0, 0, 0, 0);
  new Float32Array(about.buffer)[3] = longShare;
  new Float32Array(about.buffer).set(perZone, 8);
  const uniform = filled(about, GPUBufferUsage.UNIFORM);
  // By their bindings: see score.wgsl.
  const fixed = [uniform, ...[bits, border, interior, marks, sides, banks].map(data => filled(data))];
  made.push(...fixed);
  const destroy = () => made.forEach(buffer => buffer.destroy());
  if (await device.popErrorScope()) {
    destroy();
    throw new Error('The graphics card has too little memory to solve this.');
  }

  // `turns` is quaternions, w first, and `wants` the frames whose cuts are
  // wanted: 1 for the classic one, 2 for the wide, or both. Gives four numbers
  // for each: the classic cut, shape excess, missized share and the wide
  // cut. The missized share is of the worst area if `perZone` has
  // one that is not 0, and of all the land if not. A cut not wanted is zero.
  async function score(turns, wants = 3) {
    device.queue.writeBuffer(uniform, 16, Uint32Array.of(wants));
    const count = turns.length / 4;
    const bytes = turns.byteLength;
    const input = filled(turns);
    const output = device.createBuffer(
      { size: bytes, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC });
    const read = device.createBuffer(
      { size: bytes, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
    try {
      for (let from = 0; from < count; from += chunk) {
        const length = Math.min(chunk, count - from);
        const part = buffer => ({ buffer, offset: 16 * from, size: 16 * length });
        const encoder = device.createCommandEncoder();
        const pass = encoder.beginComputePass();
        pass.setPipeline(pipeline);
        pass.setBindGroup(0, device.createBindGroup({
          layout: pipeline.getBindGroupLayout(0),
          entries: [...fixed.slice(0, 5).map(buffer => ({ buffer })), part(input), part(output),
            ...fixed.slice(5).map(buffer => ({ buffer }))]
            .map((resource, binding) => ({ binding, resource })),
        }));
        pass.dispatchWorkgroups(Math.ceil(length / 64));
        pass.end();
        if (from + chunk >= count) encoder.copyBufferToBuffer(output, 0, read, 0, bytes);
        device.queue.submit([encoder.finish()]);
      }
      await read.mapAsync(GPUMapMode.READ);
      return new Float32Array(read.getMappedRange().slice(0));
    } finally {
      for (const buffer of [input, output, read]) buffer.destroy();
    }
  }

  return { score, destroy };
}
