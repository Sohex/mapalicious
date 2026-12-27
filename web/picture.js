// Turning what was opened into the canvas the renderer takes: at most `maxSide`
// on a side, and opaque.

// As the command line, transparent parts show white.
const PAPER = 'white';

// With `paper` null they are left as they are.
export async function readPicture(blob, maxSide, paper = PAPER) {
  const bitmap = await createImageBitmap(blob,
    { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
  const { width, height } = bitmap;
  const shrink = Math.min(1, maxSide / Math.max(width, height));
  const canvas = new OffscreenCanvas(
    Math.max(1, Math.round(width * shrink)), Math.max(1, Math.round(height * shrink)));
  const paint = canvas.getContext('2d');
  if (paper) {
    paint.fillStyle = paper;
    paint.fillRect(0, 0, canvas.width, canvas.height);
  }
  paint.imageSmoothingQuality = 'high';
  paint.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  const notes = [];
  if (shrink < 1) {
    notes.push(`The picture is ${width} by ${height}, more than the graphics card takes, `
      + `so it is shown at ${canvas.width} by ${canvas.height}.`);
  }
  // Within a pixel's rounding of twice as wide as high.
  if (Math.abs(width - 2 * height) > 2) {
    notes.push(`A world map should be twice as wide as it is high; this is ${width} by `
      + `${height}, so it will look stretched.`);
  }
  return { canvas, notes };
}

// A made-up world to turn about before a picture is opened: a few waves over the
// sphere, land where they add up high.
export function sampleWorld(width = 1024, height = 512) {
  const canvas = new OffscreenCanvas(width, height);
  const paint = canvas.getContext('2d');
  const image = paint.createImageData(width, height);
  // Each: a direction, how many waves across the globe, and a phase.
  const waves = Array.from({ length: 24 }, (_, i) => {
    const z = 1 - (i + 0.5) / 12, r = Math.sqrt(1 - z * z), turn = 2.4 * i;
    const ripple = 2 + (i * 7) % 11;
    return [r * Math.cos(turn) * ripple, z * ripple, r * Math.sin(turn) * ripple, 5 * i * i];
  });
  for (let row = 0; row < height; row++) {
    const lat = Math.PI * (0.5 - (row + 0.5) / height);
    for (let col = 0; col < width; col++) {
      const lon = Math.PI * (2 * (col + 0.5) / width - 1);
      const x = Math.cos(lat) * Math.sin(lon), y = Math.sin(lat), z = Math.cos(lat) * Math.cos(lon);
      let h = -0.25;
      for (const [a, b, c, phase] of waves) {
        h += Math.sin(a * x + b * y + c * z + phase) / Math.hypot(a, b, c);
      }
      const ice = Math.abs(lat) > 1.3 - 0.1 * h;
      const colour = ice ? [232, 238, 242]
        : h > 0 ? [104 + 70 * Math.min(h, 1), 132 + 30 * Math.min(h, 1), 82 + 36 * Math.min(h, 1)]
          : [48 + 22 * Math.max(h, -1), 98 + 34 * Math.max(h, -1), 144 + 34 * Math.max(h, -1)];
      image.data.set([...colour, 255], 4 * (row * width + col));
    }
  }
  paint.putImageData(image, 0, 0);
  return canvas;
}
