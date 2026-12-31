// Installs a debug build of the app on a running emulator or device and
// checks both privilege tiers through its real UI, and the process actions
// through the commands its buttons call:
//
//   node Android/scripts/device-test.mjs <app.apk> <sysmon-helper> [screenshot folder]
//
// Needs adb and Node 22. The UI is read over the WebView's debugging port,
// which only debug builds open.
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const [apk, helper, shots = 'screenshots'] = process.argv.slice(2);
if (!apk || !helper) throw new Error('usage: device-test.mjs <app.apk> <sysmon-helper> [screenshot folder]');
const APP = 'dev.sysmon.app';
const PORT = 9333;
const startHelper = join(dirname(fileURLToPath(import.meta.url)), 'start-helper.sh');

const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', maxBuffer: 1 << 26 }).trim();
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function until(what, check, seconds = 60) {
  const deadline = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < deadline) {
    try {
      last = await check();
      if (last) return last;
    } catch (error) {
      last = error;
    }
    await sleep(1000);
  }
  throw new Error(`timed out waiting for ${what}; last: ${last}`);
}

/** Evaluates `expression` in the app's page, waiting for a promise. */
async function inPage(expression) {
  const pages = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
  const socket = new WebSocket(pages.find((page) => page.type === 'page').webSocketDebuggerUrl);
  try {
    await new Promise((open, fail) => {
      socket.onopen = open;
      socket.onerror = () => fail(new Error('cannot reach the WebView'));
    });
    const answer = new Promise((done) => {
      socket.onmessage = (event) => done(JSON.parse(event.data));
    });
    socket.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression, returnByValue: true, awaitPromise: true } }));
    const { result } = await answer;
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
    return result.result.value;
  } finally {
    socket.close();
  }
}

const ui = () =>
  inPage(`(() => {
    const badge = document.querySelector('[data-testid="privilege-badge"]');
    return {
      tier: badge?.textContent ?? '',
      processes: Number.parseInt(badge?.nextElementSibling?.textContent ?? '0', 10),
      text: document.body.innerText,
    };
  })()`);

async function expectTier(tier, atLeast, atMost = Infinity) {
  const seen = await until(`"${tier}" with ${atLeast} or more processes`, async () => {
    const now = await ui();
    if (now.tier === tier && now.processes >= atLeast && now.processes <= atMost) return now;
    throw new Error(`"${now.tier}" with ${now.processes} processes`);
  });
  await sleep(1500);
  screenshot(tier.replace(/\W+/g, '-').toLowerCase());
  console.log(`ok: ${tier}, ${seen.processes} process(es)`);
  return seen;
}

let taken = 0;
function screenshot(name) {
  const file = join(shots, `${++taken}-${name}.png`);
  writeFileSync(file, execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 26 }));
}

/** Types into the process filter the way React notices. */
const filter = (text) =>
  inPage(`(() => {
    const input = document.querySelector('input[placeholder^="Filter"]');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, ${JSON.stringify(text)});
    input.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);

/** Names arrive just after the first frame; until then a row reads "pid-123". */
async function expectText(text) {
  await until(`"${text}" on screen`, async () => (await ui()).text.includes(text), 20);
  console.log(`ok: "${text}" is on screen`);
}

/** Runs a process action the way the UI does. Resolves to "done" or the kind of refusal. */
const act = (pid, startTimeTicks, action) =>
  inPage(`window.__TAURI_INTERNALS__
    .invoke('dispatch_process_action', ${JSON.stringify({ pid, startTimeTicks, action })})
    .then(() => 'done', (error) => error.kind ?? String(error))`);

/** The fields of /proc/[pid]/stat after the name, or null once it is gone. */
function stat(pid) {
  const line = adb('shell', `cat /proc/${pid}/stat 2>/dev/null || true`);
  if (!line) return null;
  const fields = line.slice(line.lastIndexOf(')') + 2).split(' ');
  return { state: fields[0], nice: Number(fields[16]), startTime: fields[19] };
}

async function expectAction(what, target, action, answer, holds) {
  const got = await act(target.pid, target.startTime, action);
  if (got !== answer) throw new Error(`${what}: expected "${answer}", got "${got}"`);
  await until(`${what} to show in /proc`, () => holds(stat(target.pid)), 5);
  console.log(`ok: ${what}`);
}

/** A process of the shell user's that nothing else needs. Its duration is how `stopVictim` finds it. */
const VICTIM = 'sleep 617';
function startVictim() {
  const pid = Number(adb('shell', `setsid ${VICTIM} </dev/null >/dev/null 2>&1 & echo $!`));
  return { pid, startTime: stat(pid).startTime };
}
// Whole command line only: the shell that runs pkill has these words in its own.
const stopVictim = () => adb('shell', `pkill -9 -x -f '${VICTIM}' || true`);

const untouched = (now) => now?.state === 'S' && now.nice === 0;

const SANDBOXED = 'Android Sandboxed';
const HELPER = 'Android Shizuku/ADB';

mkdirSync(shots, { recursive: true });
try {
  adb('install', '-r', apk);
  // A run that failed leaves its helper behind, and Tier 1 would never show.
  try {
    execFileSync(startHelper, ['--stop'], { stdio: 'ignore' });
  } catch {
    // None was running.
  }
  adb('logcat', '-c');
  adb('shell', 'am', 'start', '-W', '-n', `${APP}/.MainActivity`);
  const pid = await until('the app to run', () => adb('shell', 'pidof', APP));
  adb('forward', `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid}`);

  // Tier 1: sysmon's own process, named by ActivityManager.
  await expectTier(SANDBOXED, 1, 3);
  await expectText(APP);

  const live = await inPage(
    `(() => {
      const button = [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Live');
      return { right: button.getBoundingClientRect().right, width: innerWidth };
    })()`,
  );
  if (live.right > live.width) throw new Error(`"Live" ends at ${live.right} px on a ${live.width} px screen`);
  console.log('ok: the time scrubber fits the screen');

  const victim = startVictim();
  await expectAction('Tier 1 refuses to act on another process', victim, 'suspend', 'PermissionDenied', untouched);

  // Tier 2, picked up by the running app.
  console.log(execFileSync(startHelper, [helper], { encoding: 'utf8' }).trim());
  await expectTier(HELPER, 30);
  // Only the rows in view exist, so look for another app with the filter.
  await filter('com.android.systemui');
  await expectText('com.android.systemui');
  screenshot('system-ui');
  await filter('');

  // A start time that is not the victim's stands for a PID that was reused.
  const replaced = { pid: victim.pid, startTime: String(BigInt(victim.startTime) + 1n) };
  for (const action of ['suspend', 'kill', 'priority:5']) {
    await expectAction(`${action} spares a reused PID`, replaced, action, 'ProcessReplaced', untouched);
  }
  const init = { pid: 1, startTime: stat(1).startTime };
  await expectAction('the OS refuses to suspend init', init, 'suspend', 'PermissionDenied', (now) => now.state === 'S');
  await expectAction('suspend', victim, 'suspend', 'done', (now) => now.state === 'T');
  await expectAction('resume', victim, 'resume', 'done', (now) => now.state === 'S');
  await expectAction('renice', victim, 'priority:5', 'done', (now) => now.nice === 5);
  await expectAction('kill', victim, 'kill', 'done', (now) => now === null);

  // And back when the helper goes away.
  console.log(execFileSync(startHelper, ['--stop'], { encoding: 'utf8' }).trim());
  await expectTier(SANDBOXED, 1, 3);

  if (adb('shell', 'pidof', APP) !== pid) throw new Error('the app restarted during the test');
  console.log('ok: one app process throughout');
} catch (error) {
  console.error(`FAILED: ${error.message}`);
  const log = adb('logcat', '-d').split('\n');
  const show = (title, wanted) => console.error([title, ...log.filter((line) => wanted.test(line)).slice(-60)].join('\n'));
  show('SELinux denials:', /avc: /);
  show('Crashes:', /AndroidRuntime|panicked|F DEBUG/);
  console.error(`On screen:\n${await ui().then((now) => now.text, String)}`);
  screenshot('failure');
  process.exitCode = 1;
} finally {
  stopVictim();
}
