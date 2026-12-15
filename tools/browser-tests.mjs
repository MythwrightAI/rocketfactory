// Runs test binaries built for the browser in a Chromium, each test in a page of its own, and counts them (card
// rocketfactory-32; `crates/gpu/tests/browser/mod.rs` says how a test binary is made for it). `./check`'s browser
// step runs it on headless Chromium's software WebGPU; a trial runs it on another machine's Chrome.
//
//   node tools/browser-tests.mjs [options] <glue.js>...
//
// Each <glue.js> is what `wasm-bindgen --target web` made of one test binary, with its `<name>_bg.wasm` beside it, all
// in one folder, which is served on 127.0.0.1 and nothing else. A test is every function the glue exports but
// `default`, `initSync` and the `rf_` ones. For each, a page is opened, the module loaded, the test called and awaited:
// it passes when its promise resolves, and fails when it rejects, when the page reports an error (a panic aborts, and
// the abort is a trap thrown from the page's loop), or when it does not end in time. What a failing test's panic said
// is read back with `rf_panic()`.
//
//   --counts <file>   adds a line `<name> <tests run> <tests failed>` for each binary, for the gate to hold
//   --json <file>     writes every test's result, its time and what it found, as JSON
//   --trial           calls `rf_trial()` before each test: the fastest adapter, each bound measured and none held;
//                     and for a binary that exports `rf_time_prepare()` and `rf_time_pass()`, times the pass alone,
//                     the first run of six apart (it builds what the device keeps)
//   --cdp <address>   uses the Chrome whose DevTools answer there (http://host:port) instead of launching one
//   --host <name>     the host the pages are opened at (127.0.0.1; `localhost` for a browser across WSL)
//   --timeout <s>     how long one test may take (600)
//
// The browser launched is the one RF_BROWSER names, else the newest headless shell in Playwright's cache;
// RF_BROWSER_LIBS names folders of libraries it needs (colon-separated). It is started with a profile of its own, made
// and removed here, and offers WebGPU on SwiftShader's Vulkan (the flags moonglass's GPU checks use). Nothing is
// fetched: node's own WebSocket speaks the DevTools protocol, so no package is needed.
//
// It exits 0 when every test passed, 1 when one failed, and 2, saying why in a sentence, when it could not run them:
// no browser, a browser that would not start, a page that would not load.

import { spawn } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { appendFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { homedir, platform, tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';

const WEBGPU_FLAGS = ['--enable-unsafe-webgpu', '--use-angle=swiftshader', '--enable-features=Vulkan', '--use-vulkan=swiftshader', '--use-webgpu-adapter=swiftshader'];

const cannot = (why) => {
  console.error(`browser tests cannot run: ${why}`);
  process.exit(2);
};

const options = { counts: null, json: null, trial: false, cdp: null, host: '127.0.0.1', timeout: 600 };
const files = [];
for (let i = 2; i < process.argv.length; i++) {
  const arg = process.argv[i];
  const value = () => process.argv[++i] ?? cannot(`${arg} needs a value`);
  if (arg === '--counts') options.counts = value();
  else if (arg === '--json') options.json = value();
  else if (arg === '--trial') options.trial = true;
  else if (arg === '--cdp') options.cdp = value();
  else if (arg === '--host') options.host = value();
  else if (arg === '--timeout') options.timeout = Number(value());
  else if (arg.startsWith('--')) cannot(`${arg} is not an option`);
  else files.push(resolve(arg));
}
if (!files.length) cannot('no test binary was given (the glue wasm-bindgen made of one, <name>.js)');
const folder = dirname(files[0]);
if (files.some((f) => dirname(f) !== folder || !f.endsWith('.js'))) cannot('every test binary is a .js file in one folder');
const names = files.map((f) => basename(f, '.js'));
for (const name of names) if (!existsSync(join(folder, `${name}_bg.wasm`))) cannot(`${name}.js has no ${name}_bg.wasm beside it`);

// The folder's files, and an empty page to load them in, on 127.0.0.1 alone.
const TYPES = { '.js': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' };
const server = createServer(async (request, response) => {
  const path = decodeURIComponent(new URL(request.url, 'http://x').pathname);
  const send = (status, type, body) => {
    response.writeHead(status, { 'content-type': type, 'cache-control': 'no-store' });
    response.end(body);
  };
  if (path === '/') return send(200, 'text/html', '<!doctype html><meta charset="utf-8"><title>rocketfactory browser tests</title>');
  const name = path.slice(1);
  const type = TYPES[name.slice(name.lastIndexOf('.'))];
  if (!/^[A-Za-z0-9_.-]+$/.test(name) || !type) return send(404, 'text/plain', 'not here');
  try {
    send(200, type, await readFile(join(folder, name)));
  } catch {
    send(404, 'text/plain', 'not here');
  }
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
const origin = `http://${options.host}:${server.address().port}/`;

// The DevTools protocol over node's own WebSocket: a command and its answer, and events by name.
class Devtools {
  constructor(url) {
    this.socket = new WebSocket(url);
    this.next = 0;
    this.waiting = new Map();
    this.listeners = new Set();
  }
  async open() {
    await new Promise((done, failed) => {
      this.socket.onopen = done;
      this.socket.onerror = () => failed(new Error('the browser refused the DevTools connection'));
    });
    this.socket.onmessage = (event) => {
      const message = JSON.parse(event.data);
      const asked = message.id && this.waiting.get(message.id);
      if (asked) {
        this.waiting.delete(message.id);
        if (message.error) asked.failed(new Error(`${asked.method}: ${message.error.message}`));
        else asked.done(message.result);
      } else for (const listener of this.listeners) listener(message);
    };
    this.socket.onclose = () => {
      for (const asked of this.waiting.values()) asked.failed(new Error('the browser closed the DevTools connection'));
      this.waiting.clear();
    };
  }
  send(method, params = {}, sessionId = undefined) {
    const id = ++this.next;
    return new Promise((done, failed) => {
      this.waiting.set(id, { done, failed, method });
      this.socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }
  /** The event `method` of the session, within `ms`. */
  event(method, sessionId, ms) {
    return new Promise((done, failed) => {
      const timer = setTimeout(() => {
        this.listeners.delete(listener);
        failed(new Error(`${method} did not come within ${ms / 1000} s`));
      }, ms);
      const listener = (message) => {
        if (message.method !== method || message.sessionId !== sessionId) return;
        clearTimeout(timer);
        this.listeners.delete(listener);
        done(message.params);
      };
      this.listeners.add(listener);
    });
  }
  close() {
    this.socket.close();
  }
}

// What a page does, given the binary's name: load it, and with no test name the tests it exports and the adapter the
// browser offers; with one, that test's result; with `reps`, a trial's timing of its pass. It is sent to the page as
// text, so it uses nothing from here.
const inPage = async ({ name, test, trial, timeout, reps }) => {
  let fault;
  const faulted = new Promise((_, failed) => (fault = failed));
  addEventListener('error', (event) => fault(event.error ?? new Error(event.message)));
  addEventListener('unhandledrejection', (event) => fault(event.reason));
  const glue = await import(`./${name}.js`);
  await glue.default();
  const tests = Object.keys(glue).filter((key) => typeof glue[key] === 'function' && key !== 'default' && key !== 'initSync' && !key.startsWith('rf_')).sort();
  if (test === null && !reps) {
    // The adapter the browser offers, as WebGPU names it (wgpu's own name for it is often empty in a browser).
    const offered = await navigator.gpu?.requestAdapter(trial ? { powerPreference: 'high-performance' } : {});
    const info = offered?.info;
    const adapter = info ? [info.vendor, info.architecture, info.device, info.description].filter(Boolean).join(' ') + (info.isFallbackAdapter ? ' (fallback)' : '') : 'none';
    return { tests, adapter };
  }
  if (trial) glue.rf_trial();
  if (reps) {
    // A trial's timing of a pass alone: made ready once, then run `reps` times, each timed by the page's clock.
    if (!glue.rf_time_prepare || !glue.rf_time_pass) return null;
    try {
      const said = await Promise.race([glue.rf_time_prepare(), faulted]);
      const ms = [];
      for (let i = 0; i < reps; i++) {
        const began = performance.now();
        await Promise.race([glue.rf_time_pass(), faulted]);
        ms.push(performance.now() - began);
      }
      return { said, ms };
    } catch (error) {
      return { why: glue.rf_panic() || String(error?.stack ?? error) };
    }
  }
  if (!tests.includes(test)) return { ok: false, why: `the binary exports no test ${test}`, ms: 0 };
  let timer;
  const late = new Promise((_, failed) => (timer = setTimeout(() => failed(new Error(`it did not end within ${timeout} s`)), timeout * 1000)));
  const began = performance.now();
  try {
    const found = await Promise.race([glue[test](), faulted, late]);
    return { ok: true, found: String(found ?? ''), ms: performance.now() - began };
  } catch (error) {
    const ms = performance.now() - began;
    let said = '';
    try {
      said = glue.rf_panic();
    } catch {}
    return { ok: false, why: said || String(error?.stack ?? error), ms };
  } finally {
    clearTimeout(timer);
  }
};

/** `inPage` run in a page of its own, opened at the server and closed after. */
async function page(devtools, args) {
  const { targetId } = await devtools.send('Target.createTarget', { url: 'about:blank' });
  try {
    const { sessionId } = await devtools.send('Target.attachToTarget', { targetId, flatten: true });
    await devtools.send('Page.enable', {}, sessionId);
    // A browser across WSL reaches the server through a port WSL hands on a moment after it is listened on, so a
    // refusal is asked again, for ten seconds at most.
    for (let tries = 1; ; tries++) {
      const loaded = devtools.event('Page.loadEventFired', sessionId, 30000);
      const { errorText } = await devtools.send('Page.navigate', { url: origin }, sessionId);
      if (!errorText) {
        await loaded;
        break;
      }
      loaded.catch(() => {});
      if (tries === 20) throw new Error(`the page ${origin} would not load: ${errorText}`);
      await new Promise((done) => setTimeout(done, 500));
    }
    const { result, exceptionDetails } = await devtools.send(
      'Runtime.evaluate',
      { expression: `(${inPage})(${JSON.stringify(args)})`, awaitPromise: true, returnByValue: true },
      sessionId,
    );
    if (exceptionDetails) throw new Error(`the page could not load ${args.name}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
    return result.value;
  } finally {
    await devtools.send('Target.closeTarget', { targetId }).catch(() => {});
  }
}

function browserPath() {
  if (process.env.RF_BROWSER) return existsSync(process.env.RF_BROWSER) ? process.env.RF_BROWSER : null;
  const cache = join(homedir(), '.cache', 'ms-playwright');
  const shells = existsSync(cache) ? readdirSync(cache).filter((name) => /^chromium_headless_shell-\d+$/.test(name)) : [];
  shells.sort((a, b) => Number(a.split('-')[1]) - Number(b.split('-')[1]));
  const inside = platform() === 'win32' ? ['chrome-headless-shell-win64', 'chrome-headless-shell.exe'] : ['chrome-headless-shell-linux64', 'chrome-headless-shell'];
  for (const shell of shells.reverse()) {
    const path = join(cache, shell, ...inside);
    if (existsSync(path)) return path;
  }
  return null;
}

/** A Chromium of its own, with a profile of its own: its DevTools address, and how to stop it. */
async function launch() {
  const path = browserPath();
  if (!path) {
    cannot(
      process.env.RF_BROWSER
        ? `RF_BROWSER names ${process.env.RF_BROWSER}, which is not there`
        : "no Chromium was found to run the GPU tests in WebGPU: set RF_BROWSER to a Chromium (or Chrome's headless shell), or put Playwright's headless shell in its cache; the gate cannot pass without one",
    );
  }
  const profile = await mkdtemp(join(tmpdir(), 'rf-browser-'));
  const libs = (process.env.RF_BROWSER_LIBS ?? '').split(':').filter(Boolean);
  const env = libs.length ? { ...process.env, LD_LIBRARY_PATH: [...libs, process.env.LD_LIBRARY_PATH].filter(Boolean).join(':') } : process.env;
  const child = spawn(path, ['--headless', ...WEBGPU_FLAGS, `--user-data-dir=${profile}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', 'about:blank'], {
    stdio: ['ignore', 'ignore', 'pipe'],
    env,
  });
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) {
      const gone = new Promise((done) => child.once('exit', done));
      child.kill();
      await Promise.race([gone, new Promise((done) => setTimeout(done, 5000))]);
      if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    }
    await rm(profile, { recursive: true, force: true });
  };
  try {
    const address = await new Promise((done, failed) => {
      let said = '';
      const timer = setTimeout(() => failed(new Error(`${path} did not say where its DevTools listen within 30 s`)), 30000);
      child.stderr.on('data', (chunk) => {
        said += chunk;
        const found = /DevTools listening on (ws:\/\/\S+)/.exec(said);
        if (found) {
          clearTimeout(timer);
          done(found[1]);
        }
      });
      child.once('error', (error) => failed(new Error(`${path} could not be started: ${error.message}`)));
      child.once('exit', (code, signal) => failed(new Error(`${path} ended (${signal ?? code}) before its DevTools listened: ${said.trim().split('\n').slice(-3).join(' ')}`)));
    });
    child.stderr.resume();
    return { address, stop };
  } catch (error) {
    await stop();
    cannot(error.message);
  }
}

let browser;
if (options.cdp) {
  try {
    const version = await (await fetch(new URL('/json/version', options.cdp))).json();
    browser = { address: version.webSocketDebuggerUrl, stop: async () => {} };
  } catch (error) {
    cannot(`no Chrome's DevTools answered at ${options.cdp} (${error.message})`);
  }
} else {
  browser = await launch();
}

const results = [];
let status = 0;
try {
  const devtools = new Devtools(browser.address);
  await devtools.open();
  try {
    const { product } = await devtools.send('Browser.getVersion');
    console.log(`  browser: ${product}`);
    for (const name of names) {
      const base = { name, trial: options.trial, timeout: options.timeout };
      const { tests, adapter } = await page(devtools, { ...base, test: null });
      console.log(`  ${name}: WebGPU offers ${adapter || 'an adapter with no name'}`);
      let failed = 0;
      for (const test of tests) {
        const result = await page(devtools, { ...base, test });
        results.push({ binary: name, browser: product, adapter, test, ...result });
        const time = `${(result.ms / 1000).toFixed(2)} s`;
        if (result.ok) {
          console.log(`  ok ${name} ${test} (${time})`);
          for (const line of result.found.split('\n').filter(Boolean)) console.log(`       ${line}`);
        } else {
          failed += 1;
          console.log(`  failed ${name} ${test} (${time}): ${result.why}`);
        }
      }
      if (options.trial) {
        const timed = await page(devtools, { ...base, test: null, reps: 6 }).catch((error) => ({ why: error.message }));
        if (timed?.ms) {
          const [first, ...rest] = timed.ms;
          const sorted = [...rest].sort((a, b) => a - b);
          console.log(`  timed ${name}: ${timed.said}; the pass ${sorted.map((ms) => ms.toFixed(1)).join(', ')} ms (median ${sorted[2].toFixed(1)}), first ${first.toFixed(1)} ms`);
          results.push({ binary: name, browser: product, adapter, timing: timed });
        } else if (timed?.why) console.log(`  could not time ${name}: ${timed.why}`);
      }
      if (failed) status = 1;
      if (options.counts) await appendFile(options.counts, `${name} ${tests.length} ${failed}\n`);
    }
  } finally {
    devtools.close();
  }
} catch (error) {
  console.error(`browser tests cannot run: ${error.message}`);
  status = 2;
} finally {
  await browser.stop();
  server.close();
}
if (options.json) await writeFile(options.json, JSON.stringify(results, null, 2) + '\n');
process.exit(status);
