// A headless Firefox with WebGPU, driven over WebDriver BiDi, and a server for
// the pages it loads. No packages: node's own http and WebSocket.
//
// Settings, all from the environment:
//   MAPALICIOUS_FIREFOX    the browser to run (default: firefox)
//   MAPALICIOUS_VK_DRIVER  a Vulkan driver's .json, to draw on that driver only
//   MAPALICIOUS_REQUIRE_GPU=1  fail, rather than skip, without WebGPU
//   MAPALICIOUS_TMP        where profiles and other scratch files go

import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { extname, join, normalize, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = fileURLToPath(new URL('../..', import.meta.url));
export const required = process.env.MAPALICIOUS_REQUIRE_GPU === '1';

const TYPES = {
  '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.json': 'application/json', '.png': 'image/png', '.jpg': 'image/jpeg',
  '.wasm': 'application/wasm',
};

export const scratch = () =>
  mkdtemp(join(process.env.MAPALICIOUS_TMP ?? tmpdir(), 'mapalicious-web-'));

// Serves the repository, and `files` under /scratch/. A path starting /broken/n/
// is the same tree with breakages[n] applied.
async function serve(files, breakages) {
  const server = createServer(async (request, response) => {
    let path = decodeURIComponent(new URL(request.url, 'http://localhost').pathname);
    const broken = /^\/broken\/(\d+)(\/.*)$/.exec(path);
    if (broken) path = broken[2];
    const inScratch = path.startsWith('/scratch/');
    const base = inScratch ? files : root;
    const file = join(base, normalize(inScratch ? path.slice('/scratch'.length) : path));
    try {
      if (!file.startsWith(join(base, sep))) throw new Error('outside');
      let body = await readFile(file);
      const breakage = broken && breakages[broken[1]];
      if (breakage && path === `/web/${breakage.file}`) {
        const parts = body.toString().split(breakage.from);
        if (parts.length !== 2) throw new Error(`${breakage.name}: found ${parts.length - 1} times`);
        body = parts.join(breakage.to);
      }
      response.writeHead(200, {
        'content-type': TYPES[extname(file)] ?? 'application/octet-stream',
        'cache-control': 'no-store',
      });
      response.end(body);
    } catch (e) {
      response.writeHead(404);
      response.end(String(e));
    }
  });
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  return server;
}

const PREFS = {
  'dom.webgpu.enabled': true,
  'gfx.webgpu.ignore-blocklist': true,
  // Few processes, to keep the memory down.
  'dom.ipc.processCount': 1,
  'dom.ipc.processPrelaunch.enabled': false,
  'fission.autostart': false,
  'browser.shell.checkDefaultBrowser': false,
  'datareporting.policy.dataSubmissionEnabled': false,
  'toolkit.telemetry.enabled': false,
  'app.normandy.enabled': false,
  'app.update.disabledForTesting': true,
  'network.captive-portal-service.enabled': false,
  'network.connectivity-service.enabled': false,
};

async function connect(url) {
  const socket = new WebSocket(url);
  await new Promise((done, fail) => {
    socket.onopen = done;
    socket.onerror = () => fail(new Error(`cannot connect to ${url}`));
  });
  const waiting = new Map();
  const events = [];
  let sent = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    const wait = waiting.get(message.id);
    if (!wait) return void events.push(message);
    waiting.delete(message.id);
    if (message.type === 'error') wait.fail(new Error(`${message.error}: ${message.message}`));
    else wait.done(message.result);
  };
  socket.onclose = () => {
    for (const { fail } of waiting.values()) fail(new Error('the browser closed the connection'));
  };
  const call = (method, params = {}, timeout = 120_000) => new Promise((done, fail) => {
    const id = ++sent;
    const timer = setTimeout(() => fail(new Error(`${method} took over ${timeout} ms`)), timeout);
    waiting.set(id, {
      done: v => { clearTimeout(timer); done(v); },
      fail: e => { clearTimeout(timer); fail(e); },
    });
    socket.send(JSON.stringify({ id, method, params }));
  });
  return { call, events, close: () => socket.close() };
}

async function launch(profile, prefs) {
  await writeFile(join(profile, 'user.js'), Object.entries({ ...PREFS, ...prefs })
    .map(([name, value]) => `user_pref("${name}", ${JSON.stringify(value)});\n`).join(''));
  // Firefox leaves mozilla-temp files behind, so its temporary folder is one
  // that goes with the profile.
  const temp = join(profile, 'tmp');
  await mkdir(temp);
  const env = { ...process.env, HOME: profile, TMPDIR: temp, MOZ_CRASHREPORTER_DISABLE: '1' };
  const driver = process.env.MAPALICIOUS_VK_DRIVER;
  if (driver) env.VK_DRIVER_FILES = driver;
  const child = spawn(process.env.MAPALICIOUS_FIREFOX ?? 'firefox',
    ['--headless', '--no-remote', '--profile', profile, '--remote-debugging-port', '0'],
    { env, stdio: ['ignore', 'pipe', 'pipe'], detached: true });
  let output = '';
  const address = await new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error(`Firefox did not start:\n${output}`)), 90_000);
    const listen = chunk => {
      output += chunk;
      const found = /WebDriver BiDi listening on (ws:\/\/\S+)/.exec(output);
      if (found) { clearTimeout(timer); done(found[1]); }
    };
    child.stdout.on('data', listen);
    child.stderr.on('data', listen);
    child.on('error', e => { clearTimeout(timer); fail(e); });
    child.on('exit', code => { clearTimeout(timer); fail(new Error(`Firefox exited ${code}:\n${output}`)); });
  });
  return { child, address };
}

// The browser's whole process group, which only holds what was started here.
async function stop(child) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const gone = new Promise(done => child.once('exit', done));
  process.kill(-child.pid, 'SIGTERM');
  const timer = setTimeout(() => process.kill(-child.pid, 'SIGKILL'), 10_000);
  await gone;
  clearTimeout(timer);
}

// Resolves to { skip: reason } when there is no browser with WebGPU, and throws
// instead if that was required. With `gpu` false the browser is not asked for
// WebGPU, and `prefs` are added to its settings.
export async function open({ files, breakages = [], prefs = {}, gpu = true } = {}) {
  const profile = await scratch();
  const server = await serve(files ?? profile, breakages);
  const origin = `http://127.0.0.1:${server.address().port}`;
  let child, bidi;
  const close = async () => {
    bidi?.close();
    if (child) await stop(child);
    server.closeAllConnections();
    server.close();
    await rm(profile, { recursive: true, force: true, maxRetries: 5 });
  };
  const skip = async reason => {
    await close();
    if (required) throw new Error(`WebGPU is required here: ${reason}`);
    return { skip: `no WebGPU browser: ${reason}` };
  };
  try {
    let address;
    try {
      ({ child, address } = await launch(profile, prefs));
    } catch (e) {
      return await skip(e.message.slice(0, 400));
    }
    bidi = await connect(`${address}/session`);
    await bidi.call('session.new', { capabilities: {} });
    await bidi.call('session.subscribe', { events: ['log.entryAdded'] });
    const { contexts } = await bidi.call('browsingContext.getTree', {});
    const context = contexts[0].context;

    const page = {
      origin,
      goto: path => bidi.call('browsingContext.navigate',
        { context, url: origin + path, wait: 'complete' }),
      // Runs `fn` in the page with JSON arguments, and resolves to its JSON result.
      async run(fn, args = [], timeout) {
        const expression = `(async () => JSON.stringify(await (${fn})(...${JSON.stringify(args)})))()`;
        const result = await bidi.call('script.evaluate',
          { expression, target: { context }, awaitPromise: true }, timeout);
        if (result.type === 'exception') throw new Error(result.exceptionDetails.text);
        return result.result.value === undefined ? undefined : JSON.parse(result.result.value);
      },
      // The pixel ratio is left as the browser has it: an emulated one does not
      // reach devicePixelContentBoxSize.
      viewport: (width, height) => bidi.call('browsingContext.setViewport',
        { context, viewport: { width, height } }),
      async screenshot(file) {
        const { data } = await bidi.call('browsingContext.captureScreenshot', { context });
        await writeFile(file, Buffer.from(data, 'base64'));
      },
      act: actions => bidi.call('input.performActions', { context, actions }),
      // What the page has written to its console.
      log: () => bidi.events.filter(e => e.method === 'log.entryAdded')
        .map(e => `${e.params.level}: ${e.params.text}`),
    };

    if (!gpu) return { page, close };
    await page.goto('/web/tests/blank.html');
    const adapter = await page.run(async () => {
      const found = await navigator.gpu?.requestAdapter();
      if (!found) return null;
      await found.requestDevice();
      const { vendor, architecture, device, description } = found.info;
      return [vendor, architecture, device, description].filter(Boolean).join(' ');
    });
    if (adapter === null) return await skip('requestAdapter gave none');
    return { page, adapter, close };
  } catch (e) {
    await close();
    throw e;
  }
}
