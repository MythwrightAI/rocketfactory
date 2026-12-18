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
// is read back with `rf_panic()`. Time is held twice: by a timer in the page, for a test that yields, and by one here
// in node around everything a page does (loading, listing, the test), which also fails a page that crashes. A page
// ended from here has its browser stopped, by the PID this runner started it with, and started again for the next
// test; with `--cdp`, the page is closed instead.
//
//   --counts <file>   adds a line `<name> <tests run> <tests failed>` for each binary, for the gate to hold
//   --json <file>     writes every test's result, its time and what it found, as JSON
//   --trial           calls `rf_trial()` before each test: the fastest adapter, each bound measured and none held;
//                     and for a binary that exports `rf_time_prepare()` and `rf_time_pass()`, times the pass alone,
//                     the first run of six apart (it builds what the device keeps)
//   --cdp <address>   uses the Chrome whose DevTools answer there (http://host:port) instead of launching one
//   --host <name>     the host the pages are opened at (127.0.0.1; `localhost` for a browser across WSL)
//   --timeout <s>     how long one test may take, held in the page (600)
//   --beyond <s>      how much longer the runner waits, in node, before it ends a test from outside (5)
//   --browser-version <v>  the one version of Chrome's headless shell a browser launched here may be (./check pins
//                     it): any other is refused, saying the command that fetches this one. Needed unless --cdp
//
// The browser launched is the one RF_BROWSER names, else the pinned headless shell where the command the runner says
// puts it (~/.cache/ms-playwright/rocketfactory/chrome-headless-shell, inside the folder the factory's workers may
// read), else the newest headless shell in Playwright's cache; whichever it is, it must be the version pinned.
// RF_BROWSER_LIBS names folders of libraries it needs (colon-separated). It is started with a profile of its own, made
// and removed here, and offers WebGPU on SwiftShader's Vulkan (the flags moonglass's GPU checks use). Nothing is
// fetched: node's own WebSocket speaks the DevTools protocol, so no package is needed.
//
// It exits 0 when every test passed, 1 when one failed, and 2, saying why in a sentence, when it could not run them:
// no browser, a browser that would not start, a page that would not load.

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, readdirSync, rmSync } from 'node:fs';
import { appendFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createServer as createListener } from 'node:net';
import { homedir, platform, tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';

const WEBGPU_FLAGS = ['--enable-unsafe-webgpu', '--use-angle=swiftshader', '--enable-features=Vulkan', '--use-vulkan=swiftshader', '--use-webgpu-adapter=swiftshader'];
// What the launched browser is told not to do on the network: its background services off (component and safe-browsing
// updates, sync, metrics, crash reports, pings, default apps and extensions), and no host name resolves (every name
// maps to "not found"). That stops every connection by name; it does not stop one to an address written in numbers,
// which only a page or a test could ask for, and the pages served here ask for none but 127.0.0.1's. The runner
// checks the rule holds before any test runs: `localhost` must not resolve.
const QUIET_FLAGS = [
  '--disable-background-networking',
  '--disable-component-update',
  '--disable-default-apps',
  '--disable-extensions',
  '--disable-sync',
  '--disable-domain-reliability',
  '--disable-client-side-phishing-detection',
  '--disable-breakpad',
  '--no-pings',
  '--metrics-recording-only',
  '--no-service-autorun',
  '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
  // No proxy, whatever the system or the environment says: a proxy would be reached by its address, past the resolver.
  // `--no-proxy-server` does not do it in the headless shell: given a proxy in its environment, it went through it
  // (card rocketfactory-32). `direct://` as the proxy server does, and the proxy trap checks it on every run.
  '--proxy-server=direct://',
];
// What of the runner's environment the browser is given: none of the proxy variables it filters, in either case:
// `http_proxy`, `https_proxy`, `all_proxy`, `no_proxy`, `ftp_proxy`, `socks_proxy`, `auto_proxy`, `SOCKS_SERVER` and
// `SOCKS_VERSION` (the last three among those Chromium reads on Linux; `auto_proxy`, a script's address, ahead of the
// others, so an inherited one would steer the browser away from the trap). In their place, `http_proxy`, `https_proxy`
// and `all_proxy` name the runner's own trap (below), so a browser that took a proxy from its environment, past
// `--proxy-server=direct://`, would be seen to.
const PROXY_NAMES = /^((https?|all|no|ftp|socks|auto)_proxy|socks_(server|version))$/i;
function browserEnv(libs, trap) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !PROXY_NAMES.test(name)));
  for (const name of ['http_proxy', 'https_proxy', 'all_proxy']) env[name] = env[name.toUpperCase()] = trap;
  if (libs.length) env.LD_LIBRARY_PATH = [...libs, process.env.LD_LIBRARY_PATH].filter(Boolean).join(':');
  return env;
}
// How long the runner itself, in node, gives a page: 60 s to load the module and list its tests, and `--beyond` past a
// test's own timer (`--timeout`, held in the page) before it is ended from outside. The page's timer cannot fire while a test
// keeps the page's thread (a loop that never yields), and a crashed page answers nothing: these fire anyway.
const LIST_LIMIT = 60;
// The functions a binary exports for the runner, beside its tests (crates/gpu/tests/browser/mod.rs). Any other `rf_`
// function fails the binary: a test named so would never run.
const HELPERS = ['rf_panic', 'rf_trial', 'rf_time_prepare', 'rf_time_pass'];

const cannot = (why) => {
  console.error(`browser tests cannot run: ${why}`);
  process.exit(2);
};

const options = { counts: null, json: null, trial: false, cdp: null, host: '127.0.0.1', timeout: 600, beyond: 5, version: null };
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
  else if (arg === '--beyond') options.beyond = Number(value());
  else if (arg === '--browser-version') options.version = value();
  else if (arg.startsWith('--')) cannot(`${arg} is not an option`);
  else files.push(resolve(arg));
}
if (!files.length) cannot('no test binary was given (the glue wasm-bindgen made of one, <name>.js)');
if (!options.cdp && !/^\d+\.\d+\.\d+\.\d+$/.test(options.version ?? '')) cannot('--browser-version is the pinned headless shell\'s version, four numbers (./check gives it)');
/** The one command that fetches the pinned headless shell to where the runner looks for it. */
const fetchCommand = () => `npx @puppeteer/browsers install chrome-headless-shell@${options.version} --path ~/.cache/ms-playwright/rocketfactory`;
for (const key of ['timeout', 'beyond']) if (!(options[key] > 0)) cannot(`--${key} is a number of seconds above 0`);
const folder = dirname(files[0]);
if (files.some((f) => dirname(f) !== folder || !f.endsWith('.js'))) cannot('every test binary is a .js file in one folder');
const names = files.map((f) => basename(f, '.js'));
for (const name of names) if (!["audio-output", "audio-canary"].includes(name) && !existsSync(join(folder, `${name}_bg.wasm`))) cannot(`${name}.js has no ${name}_bg.wasm beside it`);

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

// The proxy trap: a listener on 127.0.0.1 that the launched browser's proxy variables all name, and that nothing should
// ever reach. Before any test, each browser launched (one started again included) is sent to a name nothing resolves
// (http://rf-proxy-canary.invalid/), which a browser using a proxy would hand to it. Every connection it takes is
// counted and closed at once; one at any time in the run fails it. With the proxy flag taken away, it caught the
// browser going through it (card rocketfactory-32).
const trap = { connections: 0 };
const trapListener = createListener((socket) => {
  trap.connections += 1;
  socket.destroy();
});
await new Promise((done) => trapListener.listen(0, '127.0.0.1', done));
trap.address = `http://127.0.0.1:${trapListener.address().port}`;
const trapSprung = () => `the browser connected to the proxy its environment named (${trap.connections} connection(s) to ${trap.address}), so it would reach the network through a proxy`;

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
    const helpers = Object.keys(glue).filter((key) => key.startsWith('rf_'));
    return { tests, adapter, helpers };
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

/** What ended a page from outside it: the runner's own limit, or the page's crash. */
class Ended extends Error {}

/** `promise`, or an `Ended` after `seconds`, as node's clock has it. */
function limited(promise, seconds, what) {
  let timer;
  const late = new Promise((_, failed) => (timer = setTimeout(() => failed(new Ended(`${what} did not end within ${seconds} s, held by the runner outside the page`)), seconds * 1000)));
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

/** `inPage` run in a page of its own, opened at the server and closed after, within `seconds` held here. */
async function page(devtools, args, seconds) {
  const { targetId } = await limited(devtools.send('Target.createTarget', { url: 'about:blank' }), 30, 'opening a page');
  let stopListening = () => {};
  try {
    return await limited(
      (async () => {
        const { sessionId } = await devtools.send('Target.attachToTarget', { targetId, flatten: true });
        // A crashed page, or one detached from under the runner, ends what it was doing.
        const crashed = new Promise((_, failed) => {
          const listener = (message) => {
            if (message.method === 'Inspector.targetCrashed' && message.sessionId === sessionId) failed(new Ended('the page crashed'));
            if (message.method === 'Target.detachedFromTarget' && message.params?.sessionId === sessionId) failed(new Ended('the page was taken away'));
          };
          devtools.listeners.add(listener);
          stopListening = () => devtools.listeners.delete(listener);
        });
        crashed.catch(() => {});
        await devtools.send('Inspector.enable', {}, sessionId);
        return await Promise.race([crashed, inSession(devtools, sessionId, args)]);
      })(),
      seconds,
      args.test ? `the test ${args.test}` : `loading ${args.name}`,
    );
  } finally {
    stopListening();
    await limited(devtools.send('Target.closeTarget', { targetId }), 5, 'closing the page').catch(() => {});
  }
}

/** The page loaded from the server, and `inPage` evaluated in it. */
async function inSession(devtools, sessionId, args) {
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
}

function browserPath() {
  if (process.env.RF_BROWSER) return existsSync(process.env.RF_BROWSER) ? process.env.RF_BROWSER : null;
  // Where the fetch command puts the pinned version: @puppeteer/browsers' layout under the path it is given.
  const os = { win32: ['win64', 'chrome-headless-shell-win64', 'chrome-headless-shell.exe'], darwin: ['mac-arm64', 'chrome-headless-shell-mac-arm64', 'chrome-headless-shell'] }[platform()] ?? ['linux', 'chrome-headless-shell-linux64', 'chrome-headless-shell'];
  const found = [join(homedir(), '.cache', 'ms-playwright', 'rocketfactory', 'chrome-headless-shell', `${os[0]}-${options.version}`, os[1], os[2])];
  const cache = join(homedir(), '.cache', 'ms-playwright');
  const shells = existsSync(cache) ? readdirSync(cache).filter((name) => /^chromium_headless_shell-\d+$/.test(name)) : [];
  shells.sort((a, b) => Number(b.split('-')[1]) - Number(a.split('-')[1]));
  found.push(...shells.map((shell) => join(cache, shell, os[1], os[2])));
  const there = found.filter((path) => existsSync(path));
  // The one that says it is the pinned version, where a shell says its version (not on Windows); else the first, which
  // the version asked of it once started then holds to the pin.
  const says = (path) => spawnSync(path, ['--version'], { encoding: 'utf8', timeout: 10000 }).stdout ?? '';
  return there.find((path) => platform() !== 'win32' && says(path).includes(` ${options.version}`)) ?? there[0] ?? null;
}

/** A Chromium of its own, with a profile of its own: its DevTools address, and how to stop it. */
async function launch() {
  const path = browserPath();
  if (!path) {
    cannot(
      process.env.RF_BROWSER
        ? `RF_BROWSER names ${process.env.RF_BROWSER}, which is not there`
        : `no headless shell was found to run the GPU tests in WebGPU, and the gate cannot pass without its pinned one, ${options.version}: fetch it with \`${fetchCommand()}\``,
    );
  }
  const profile = await mkdtemp(join(tmpdir(), 'rf-browser-'));
  const libs = (process.env.RF_BROWSER_LIBS ?? '').split(':').filter(Boolean);
  const env = browserEnv(libs, trap.address);
  const child = spawn(path, ['--headless', ...WEBGPU_FLAGS, ...QUIET_FLAGS, `--user-data-dir=${profile}`, '--remote-debugging-port=0', '--no-first-run', '--no-default-browser-check', 'about:blank'], {
    stdio: ['ignore', 'ignore', 'pipe'],
    env,
  });
  // However the runner ends, even by an error nothing caught, the browser it started goes with it, by its own PID.
  const leaving = () => {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    rmSync(profile, { recursive: true, force: true });
  };
  process.once('exit', leaving);
  // Stopped by the PID it was started with, and no other.
  const stop = async () => {
    process.removeListener('exit', leaving);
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

/** A browser and its DevTools, connected: launched here, or the one `--cdp` names. */
async function connect() {
  let browser;
  if (options.cdp) {
    try {
      const version = await (await fetch(new URL('/json/version', options.cdp))).json();
      browser = { address: version.webSocketDebuggerUrl, stop: async () => {}, launched: false };
    } catch (error) {
      cannot(`no Chrome's DevTools answered at ${options.cdp} (${error.message})`);
    }
  } else {
    browser = { ...(await launch()), launched: true };
  }
  const devtools = new Devtools(browser.address);
  try {
    await limited(devtools.open(), 30, 'the DevTools connection');
    // Every browser launched here, the first and each started again after a page was ended, is checked before it is
    // given a test; a `--cdp` browser was started by somebody else, without these flags, and is not held to them.
    if (browser.launched) await limited(pinnedHolds(devtools), 30, "asking the browser its version");
    if (browser.launched) await limited(resolverHolds(devtools), 30, 'the resolver and proxy check');
  } catch (error) {
    await browser.stop();
    cannot(error.message);
  }
  return { browser, devtools };
}

/** A browser launched here is the pinned headless shell, that version and no other. */
async function pinnedHolds(devtools) {
  const { product } = await devtools.send('Browser.getVersion');
  const version = /^HeadlessChrome\/(\d+\.\d+\.\d+\.\d+)$/.exec(product ?? '')?.[1];
  if (version !== options.version) {
    throw new Error(`the browser is ${product || 'one that did not say its version'}, and the gate is pinned to Chrome's headless shell ${options.version} and no other: fetch it with \`${fetchCommand()}\``);
  }
}

/**
 * In a browser launched here, `localhost` must not resolve (the resolver rule holds), and a name nothing resolves must
 * fail as not resolved, without reaching the trap. The trap proves the browser took no proxy only where it reads the
 * proxy variables (Linux without a desktop's own settings); where it does not (Windows, or a GNOME or KDE session),
 * the strict `NAME_NOT_RESOLVED` is what proves it: a proxy from the system's settings, working or dead, would answer
 * with another error, or with a page of its own.
 */
async function resolverHolds(devtools) {
  const { targetId } = await devtools.send('Target.createTarget', { url: 'about:blank' });
  try {
    const { sessionId } = await devtools.send('Target.attachToTarget', { targetId, flatten: true });
    const { errorText } = await devtools.send('Page.navigate', { url: `http://localhost:${server.address().port}/` }, sessionId);
    if (!/NAME_NOT_RESOLVED/.test(errorText ?? '')) {
      throw new Error(`the browser resolved localhost (${errorText || 'the page loaded'}), so its rule that no host name resolves did not hold`);
    }
    // A name no resolver knows, asked for: through a proxy it would reach the trap, which it must not.
    const canary = await devtools.send('Page.navigate', { url: 'http://rf-proxy-canary.invalid/' }, sessionId);
    if (trap.connections) throw new Error(trapSprung());
    if (!/NAME_NOT_RESOLVED/.test(canary.errorText ?? '')) {
      throw new Error(`asked for http://rf-proxy-canary.invalid/, a name nothing resolves, the browser did not say it was not resolved (${canary.errorText || 'the page loaded'}), so a proxy may have taken it`);
    }
  } finally {
    await devtools.send('Target.closeTarget', { targetId }).catch(() => {});
  }
}

// Output read by a reader that has gone (a pipe closed early) is not a reason to leave a browser behind.
process.stdout.on('error', () => {});
const results = [];
let status = 0;
let connected = await connect();
try {
  const { product } = await limited(connected.devtools.send('Browser.getVersion'), 30, 'asking the browser its version');
  console.log(`  browser: ${product}`);
  // A page ended from outside (its limit, or a crash): its browser stopped and started again, or with --cdp left be.
  const restart = async () => {
    connected.devtools.close();
    await connected.browser.stop();
    if (connected.browser.launched) connected = await connect();
  };
  for (const name of names) {
    const base = { name, trial: options.trial, timeout: options.timeout };
    let listed;
    try {
      listed = await page(connected.devtools, { ...base, test: null }, LIST_LIMIT);
    } catch (error) {
      throw new Error(`${name} could not be loaded and its tests listed: ${error.message}`);
    }
    const { tests, adapter, helpers } = listed;
    console.log(`  ${name}: WebGPU offers ${adapter || 'an adapter with no name'}`);
    let failed = 0;
    for (const helper of helpers.filter((helper) => !HELPERS.includes(helper))) {
      failed += 1;
      console.log(`  failed ${name}: it exports ${helper}, which is no helper of the runner's (${HELPERS.join(', ')}), and a test named rf_ would never run`);
    }
    for (const test of tests) {
      const began = performance.now();
      let result;
      try {
        result = await page(connected.devtools, { ...base, test }, options.timeout + options.beyond);
      } catch (error) {
        const ended = error instanceof Ended;
        result = { ok: false, why: `${error.message}${connected.browser.launched ? '; its browser was stopped and started again' : ''}`, ms: performance.now() - began };
        if (ended || connected.devtools.socket.readyState !== WebSocket.OPEN) await restart();
      }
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
      const timed = await page(connected.devtools, { ...base, test: null, reps: 6 }, options.timeout + options.beyond).catch((error) => ({ why: error.message }));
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
} catch (error) {
  console.error(`browser tests cannot run: ${error.message}`);
  status = 2;
} finally {
  connected.devtools.close();
  await connected.browser.stop();
  server.close();
  trapListener.close();
}
// Any connection to the trap, at any time in the run, fails it, whatever the tests said (said once).
if (trap.connections && status !== 2) {
  console.error(`browser tests cannot run: ${trapSprung()}`);
  status = 2;
}
if (options.json) await writeFile(options.json, JSON.stringify(results, null, 2) + '\n');
process.exit(status);
