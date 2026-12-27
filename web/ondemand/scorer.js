// Scores orientations on the GPU, with score.wgsl, on the device the viewer
// draws with. The same card draws the desktop, so a batch goes as many short
// jobs, sent at once.

// Orientations to a job: about 5 ms of a small integrated card. A multiple of
// 16, so that the parts of a buffer start where one may.
export const CHUNK = 512;

// `code` is score.wgsl. `world` is the mask and the samples, as the worker
// gives them.
export async function createScorer(device, code, world, chunk = CHUNK) {
  const { bits, width, height, border, interior, marks } = world;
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
  const fixed = [
    filled(Uint32Array.of(width, height), GPUBufferUsage.UNIFORM),
    ...[bits, border, interior, marks].map(data => filled(data)),
  ];
  made.push(...fixed);
  const destroy = () => made.forEach(buffer => buffer.destroy());
  if (await device.popErrorScope()) {
    destroy();
    throw new Error('The graphics card has too little memory to solve this.');
  }

  // `turns` is quaternions, w first. Gives four numbers for each: cut, shape
  // excess, mis-scaled share and nothing.
  async function score(turns) {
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
          entries: [...fixed.map(buffer => ({ buffer })), part(input), part(output)]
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
