// What the page downloads, each file compressed with brotli on its own as a
// server would. Two limits, from the plan: the viewer's first download, every
// file in web/ but those below, and the wasm that finding the land and solving
// load. ondemand/, projections/ and the second wasm, the other projections'
// searches, are only reported. Run it with node, after scripts/build-web.sh; it
// fails over either limit.
//
//   node web/tests/size.mjs          both
//   node web/tests/size.mjs first    the first download, which needs no build
//   node web/tests/size.mjs wasm

import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { brotliCompressSync, constants } from 'node:zlib';

export const LIMIT = 14_500;
export const WASM_LIMIT = 60_000;

const web = fileURLToPath(new URL('..', import.meta.url));

export function measure(directory, skip = []) {
  return readdirSync(directory, { withFileTypes: true })
    .filter(entry => !skip.includes(entry.name))
    .map(entry => {
      if (!entry.isFile()) throw new Error(`${directory}/${entry.name} is not counted`);
      const bytes = readFileSync(`${directory}/${entry.name}`);
      const packed = brotliCompressSync(bytes,
        { params: { [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY } });
      return { name: entry.name, raw: bytes.length, brotli: packed.length };
    })
    .sort((a, b) => b.brotli - a.brotli);
}

function report(title, files) {
  const total = key => files.reduce((sum, file) => sum + file[key], 0);
  console.log(title);
  for (const { name, raw, brotli } of [...files,
    { name: 'total', raw: total('raw'), brotli: total('brotli') }]) {
    console.log(`  ${name.padEnd(26)}${String(raw).padStart(8)}${String(brotli).padStart(8)}`);
  }
  return total('brotli');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const over = (what, size, limit) => {
    if (size <= limit) return;
    console.error(`${what} is over the limit of ${limit} bytes by ${size - limit}`);
    process.exitCode = 1;
  };
  const [only] = process.argv.slice(2);
  if (only !== 'wasm') {
    // package.json only tells node what the .js files are.
    const first = report('the first download',
      measure(web, ['tests', 'package.json', 'ondemand', 'projections', 'pkg']));
    over('the first download', first, LIMIT);
  }
  if (only !== 'first') {
    report('on demand, without the wasm', measure(`${web}/ondemand`));
    report('on demand, for the other projections', measure(`${web}/projections`));
    if (!existsSync(`${web}/pkg`)) {
      console.error('web/pkg/ is not built: run scripts/build-web.sh');
      process.exitCode = 1;
    } else {
      const built = measure(`${web}/pkg`);
      const searches = file => file.name.includes('searches');
      report('built by scripts/build-web.sh', built.filter(file => !searches(file)));
      report('for the searches of the other projections', built.filter(searches));
      const wasm = built.find(file => file.name === 'mapalicious_wasm_bg.wasm').brotli;
      over('the wasm', wasm, WASM_LIMIT);
    }
  }
}
