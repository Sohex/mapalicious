// The WebGPU side: the table's texture, the picture's levels of detail, drawing,
// and the inverse at many points. It knows nothing of the page.

import { unpackTable } from './table.js';

// The bytes of the shader's View: a mat3x3f, two vec2f and four f32.
const UNIFORM_BYTES = 80;

async function fetched(name) {
  const response = await fetch(new URL(name, import.meta.url));
  if (!response.ok) throw new Error(`cannot fetch ${name}: ${response.status}`);
  return response;
}

// Everything on one device, drawing to targets of `format`. `onLost` is told if
// the device goes, after which this renderer is no use.
export async function createRenderer(format, onLost) {
  const [generated, map, levels, packed] = await Promise.all([
    fetched('generated.wgsl').then(r => r.text()),
    fetched('map.wgsl').then(r => r.text()),
    fetched('picture.wgsl').then(r => r.text()),
    fetched('table.bin').then(r => r.arrayBuffer()),
  ]);
  const adapter = await navigator.gpu?.requestAdapter();
  if (!adapter) throw new Error('This browser cannot draw with WebGPU here.');
  const device = await adapter.requestDevice();
  device.lost.then(onLost);

  const code = generated + map;
  const picture = device.createShaderModule({ code: levels });
  const drawing = (code, entryPoint, target) => device.createRenderPipelineAsync({
    layout: 'auto',
    vertex: { module: code },
    fragment: { module: code, entryPoint, targets: [{ format: target }] },
  });
  // `own` is what this shader alone binds.
  async function make(code, own) {
    const module = device.createShaderModule({ code });
    const [shade, many] = await Promise.all([
      drawing(module, 'shade', format),
      device.createComputePipelineAsync({ layout: 'auto', compute: { module, entryPoint: 'many' } }),
    ]);
    return { shade, many, own, code };
  }
  const [halve, alongRows] = await Promise.all([
    drawing(picture, 'halve', 'rgba8unorm'),
    drawing(picture, 'along_rows', 'rgba8unorm'),
  ]);

  const texels = unpackTable(new Uint8Array(packed));
  const side = Math.sqrt(texels.length / 4);
  const table = device.createTexture({
    size: [side, side],
    format: 'rgba32float',
    usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
  });
  device.queue.writeTexture({ texture: table }, texels, { bytesPerRow: 16 * side }, [side, side]);
  const tetra = await make(code, { 0: table.createView() });
  const shared = code.slice(0, code.indexOf('// --- The tetrahedral'));

  const uniform = device.createBuffer({
    size: UNIFORM_BYTES,
    usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
  });
  // Longitude wraps and latitude does not.
  const smoothly = device.createSampler({
    addressModeU: 'repeat', magFilter: 'linear', minFilter: 'linear', mipmapFilter: 'linear',
  });
  const bind = (pipeline, resources) => device.createBindGroup({
    layout: pipeline.getBindGroupLayout(0),
    entries: Object.entries(resources).map(([binding, resource]) =>
      ({ binding: +binding, resource })),
  });

  // `rotation` is a matrix by rows. `slide` is of the tetrahedral map's wide
  // frame, or null for its classic one.
  function setView({ rotation, origin = [0, 0], step = [1, 1], dpr = 1,
    graticule = false, dim = 0, slide = null }) {
    const data = new Float32Array(UNIFORM_BYTES / 4);
    // WGSL takes the columns, each padded to four.
    for (let column = 0; column < 3; column++) {
      data.set(rotation.map(row => row[column]), 4 * column);
    }
    data.set([...origin, ...step, dpr, graticule ? 1 : 0, dim, slide ?? -1], 12);
    device.queue.writeBuffer(uniform, 0, data);
  }

  function pass(encoder, pipeline, target, group) {
    const draw = encoder.beginRenderPass({
      colorAttachments: [{ view: target, loadOp: 'clear', storeOp: 'store' }],
    });
    draw.setPipeline(pipeline);
    draw.setBindGroup(0, group);
    draw.draw(3);
    draw.end();
  }

  let kept = [];

  // Takes an image source (a canvas, say) no larger than maxSide, and makes its
  // levels of detail.
  async function setPicture(source) {
    const size = [source.width, source.height];
    const count = 1 + Math.floor(Math.log2(Math.max(...size)));
    device.pushErrorScope('out-of-memory');
    const texture = mipLevelCount => device.createTexture({
      size,
      mipLevelCount,
      format: 'rgba8unorm',
      usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST
        | GPUTextureUsage.RENDER_ATTACHMENT,
    });
    const asIs = texture(1), halved = texture(count), made = texture(count);
    for (const to of [asIs, halved]) {
      device.queue.copyExternalImageToTexture({ source }, { texture: to }, size);
    }
    const encoder = device.createCommandEncoder();
    const level = (texture, i) => texture.createView({ baseMipLevel: i, mipLevelCount: 1 });
    const from = (pipeline, i) =>
      bind(pipeline, { 0: level(halved, i), 1: smoothly });
    for (let i = 0; i < count; i++) {
      if (i > 0) pass(encoder, halve, level(halved, i), from(halve, i - 1));
      pass(encoder, alongRows, level(made, i), from(alongRows, i));
    }
    device.queue.submit([encoder.finish()]);
    const failed = await device.popErrorScope();
    halved.destroy();
    if (failed) {
      made.destroy();
      asIs.destroy();
      throw new Error('The graphics card has too little memory for this picture.');
    }
    for (const old of kept) old.destroy();
    kept = [asIs, made];
  }

  // Draws over the whole of the texture view `target`.
  function draw(target, view) {
    setView(view);
    const { shade, own } = view.kind ?? tetra;
    const [asIs, made] = kept;
    const encoder = device.createCommandEncoder();
    pass(encoder, shade, target, bind(shade, {
      ...own, 1: { buffer: uniform }, 4: made.createView(), 5: smoothly, 6: asIs.createView(),
    }));
    device.queue.submit([encoder.finish()]);
  }

  // The oriented vector at each plane point of `points`, x and y in turn, four
  // numbers to each.
  async function inverse(points, rotation, { many, own } = tetra, slide = null) {
    const count = points.length / 2;
    const buffer = (size, usage) => device.createBuffer({ size, usage });
    const input = buffer(8 * count, GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST);
    const output = buffer(16 * count, GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC);
    const read = buffer(16 * count, GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST);
    device.queue.writeBuffer(input, 0, points);
    setView({ rotation, slide });
    const encoder = device.createCommandEncoder();
    const compute = encoder.beginComputePass();
    compute.setPipeline(many);
    compute.setBindGroup(0, bind(many, {
      ...own, 1: { buffer: uniform }, 2: { buffer: input }, 3: { buffer: output },
    }));
    const groups = Math.ceil(count / 64);
    compute.dispatchWorkgroups(Math.min(groups, 4096), Math.ceil(groups / 4096));
    compute.end();
    encoder.copyBufferToBuffer(output, 0, read, 0, 16 * count);
    device.queue.submit([encoder.finish()]);
    await read.mapAsync(GPUMapMode.READ);
    const vectors = new Float32Array(read.getMappedRange().slice(0));
    for (const used of [input, output, read]) used.destroy();
    return vectors;
  }

  return {
    device,
    info: adapter.info,
    maxSide: device.limits.maxTextureDimension2D,
    // For a shader drawing over the map of `kind`.
    parts: (kind = tetra) => ({ ...kind, uniform }),
    shared,
    make,
    setPicture,
    draw,
    inverse,
  };
}
