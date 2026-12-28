// Saving the map as a PNG: drawn by the viewer's renderer in tiles, so it is the
// picture on screen at any width.

// A tile's side. Even, so that the pixels the shader takes slopes over pair up
// as they would in one drawing.
export const TILE = 1024;
// Tiles sent before waiting for the first.
const AT_ONCE = 8;
// Wider is the command line's job: it needs no card and little memory.
export const WIDTHS = [2000, 4000, 8000];

// The tiles of a picture, row by row.
export function tiles(width, height, side = TILE) {
  const made = [];
  for (let y = 0; y < height; y += side) {
    for (let x = 0; x < width; x += side) {
      made.push({ x, y, width: Math.min(side, width - x), height: Math.min(side, height - y) });
    }
  }
  return made;
}

// The view that draws `tile` of a map `width` by `height` pixels of the box
// [left, bottom, width, height], and nothing else.
export function tileView(tile, width, height, [x0, y0, across, up]) {
  return {
    origin: [x0 + tile.x * across / width, y0 + up - tile.y / height * up],
    step: [across / width, -up / height],
  };
}

// The map's pixels, red, green, blue and alpha, handed a tile at a time to
// `put(pixels, tile)`. `view` is what renderer.draw takes, less origin and step.
export async function drawTiles({ renderer, format, view, width, height, box, put, side = TILE }) {
  const { device } = renderer;
  const all = tiles(width, height, side);
  for (let first = 0; first < all.length; first += AT_ONCE) {
    const sent = all.slice(first, first + AT_ONCE).map(tile => {
      const target = device.createTexture({
        size: [tile.width, tile.height], format,
        usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC,
      });
      const stride = Math.ceil(tile.width / 64) * 256;
      const read = device.createBuffer(
        { size: stride * tile.height, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
      renderer.draw(target.createView(), { ...view, ...tileView(tile, width, height, box) });
      const encoder = device.createCommandEncoder();
      encoder.copyTextureToBuffer({ texture: target }, { buffer: read, bytesPerRow: stride },
        [tile.width, tile.height]);
      device.queue.submit([encoder.finish()]);
      return { tile, target, read, stride };
    });
    for (const { tile, target, read, stride } of sent) {
      await read.mapAsync(GPUMapMode.READ);
      const bytes = new Uint8Array(read.getMappedRange());
      const pixels = new Uint8ClampedArray(4 * tile.width * tile.height);
      for (let y = 0; y < tile.height; y++) {
        pixels.set(bytes.subarray(y * stride, y * stride + 4 * tile.width), 4 * tile.width * y);
      }
      if (format.startsWith('bgra')) {
        for (let i = 0; i < pixels.length; i += 4) {
          [pixels[i], pixels[i + 2]] = [pixels[i + 2], pixels[i]];
        }
      }
      target.destroy();
      read.destroy();
      put(pixels, tile);
    }
  }
}

// A PNG of the map, `width` pixels wide. The rest is as drawTiles takes.
export async function drawPng({ width, box, ...rest }) {
  const height = Math.round(width * box[3] / box[2]);
  const canvas = new OffscreenCanvas(width, height);
  const paint = canvas.getContext('2d');
  await drawTiles({
    ...rest, width, height, box,
    put: (pixels, tile) => paint.putImageData(
      new ImageData(pixels, tile.width, tile.height), tile.x, tile.y),
  });
  return canvas.convertToBlob({ type: 'image/png' });
}
