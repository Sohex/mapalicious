// Reads the fixtures' .npy arrays: version 1.0, little-endian, C order.

const TYPES = { '<f8': Float64Array, '<i4': Int32Array, '|u1': Uint8Array };

export function parseNpy(bytes) {
  const view = new DataView(bytes);
  const start = 10 + view.getUint16(8, true);
  const header = new TextDecoder().decode(new Uint8Array(bytes, 10, start - 10));
  const [, descr] = /'descr': '([^']+)'/.exec(header);
  const [, shape] = /'shape': \(([^)]*)\)/.exec(header);
  if (!header.includes("'fortran_order': False") || !TYPES[descr]) {
    throw new Error(`cannot read ${header}`);
  }
  return {
    shape: shape.split(',').filter(n => n.trim()).map(Number),
    data: new TYPES[descr](bytes.slice(start)),
  };
}
