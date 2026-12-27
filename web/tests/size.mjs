// The viewer's download, which the plan holds to 14.5 KB with brotli: every
// file in web/ outside tests/, each compressed on its own as a server would.
// Run it with node; it fails over the limit.

import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { brotliCompressSync, constants } from 'node:zlib';

export const LIMIT = 14_500;

export function measure(directory = fileURLToPath(new URL('..', import.meta.url))) {
  return readdirSync(directory, { withFileTypes: true })
    // package.json only tells node what the .js files are.
    .filter(entry => !['tests', 'package.json'].includes(entry.name))
    .map(entry => {
      if (!entry.isFile()) throw new Error(`web/${entry.name} is not counted`);
      const bytes = readFileSync(`${directory}/${entry.name}`);
      const packed = brotliCompressSync(bytes,
        { params: { [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY } });
      return { name: entry.name, raw: bytes.length, brotli: packed.length };
    })
    .sort((a, b) => b.brotli - a.brotli);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const files = measure();
  const total = key => files.reduce((sum, file) => sum + file[key], 0);
  for (const { name, raw, brotli } of [...files,
    { name: 'total', raw: total('raw'), brotli: total('brotli') }]) {
    console.log(`${name.padEnd(16)}${String(raw).padStart(8)}${String(brotli).padStart(8)}`);
  }
  if (total('brotli') > LIMIT) {
    console.error(`over the limit of ${LIMIT} bytes by ${total('brotli') - LIMIT}`);
    process.exit(1);
  }
}
