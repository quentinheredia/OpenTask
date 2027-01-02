/** Made-up telemetry for running the UI in a browser, outside Tauri. */
import { makeProcessKeyString } from './decoder';
import type {
  DecodedSystemSnapshot,
  ProcessDelta,
  ProcessDetails,
  StaticProcessInfo,
} from './types';

const MIB = 1024 ** 2;
const GIB = 1024 ** 3;
const BACKGROUND_PROCESSES = 200;
const FIRST_BACKGROUND_PID = 20_000;
const WITHHELD_EVERY = 10;
const CORES = 8;

interface DemoApp {
  pid: number;
  name: string;
  cmdline: string;
  user: string;
  group: string | null;
  cpu: number;
  rssMib: number;
  threads: number;
  readMibps?: number;
  writeMibps?: number;
  rxMibps?: number;
  txMibps?: number;
}

const APPS: readonly DemoApp[] = [
  { pid: 12048, name: 'rustc', cmdline: 'rustc --crate-name sysmon_core', user: 'developer', group: 'cargo.scope', cpu: 18.5, rssMib: 1864, threads: 14, readMibps: 6, writeMibps: 14 },
  { pid: 12012, name: 'cargo', cmdline: 'cargo check --workspace', user: 'developer', group: 'cargo.scope', cpu: 12.1, rssMib: 684, threads: 32, readMibps: 72, writeMibps: 30 },
  { pid: 3412, name: 'firefox', cmdline: 'firefox --private-window', user: 'developer', group: 'firefox.scope', cpu: 5.8, rssMib: 2190, threads: 64, readMibps: 2, writeMibps: 1, rxMibps: 5.9, txMibps: 1.6 },
  { pid: 4591, name: 'node', cmdline: 'node crates/sysmon-app/ui/node_modules/.bin/vite', user: 'developer', group: 'vite.scope', cpu: 3.2, rssMib: 512, threads: 18, readMibps: 1, rxMibps: 0.4, txMibps: 0.9 },
  { pid: 13101, name: 'sysmon-app', cmdline: 'sysmon-app', user: 'developer', group: null, cpu: 1.4, rssMib: 340, threads: 12 },
  { pid: 2894, name: 'postgres', cmdline: 'postgres: user dbname [idle]', user: 'postgres', group: 'docker/db', cpu: 0.8, rssMib: 210, threads: 8, readMibps: 9, writeMibps: 2, rxMibps: 0.3, txMibps: 0.5 },
  { pid: 15420, name: 'sysmon-tui', cmdline: 'sysmon-tui --release', user: 'developer', group: null, cpu: 0.4, rssMib: 32, threads: 6 },
  { pid: 2210, name: 'syncthing', cmdline: 'syncthing serve --no-browser', user: 'developer', group: 'syncthing.service', cpu: 0.6, rssMib: 148, threads: 21, readMibps: 2, writeMibps: 1, rxMibps: 1.1, txMibps: 1.3 },
  { pid: 8910, name: 'python3', cmdline: 'python3 dev_orchestrator.py', user: 'developer', group: null, cpu: 0.3, rssMib: 88, threads: 2 },
];

/** A bumpy but repeatable factor around 1. */
function bump(tick: number, seed: number): number {
  const slow = Math.sin(tick / 9 + seed) * 0.28;
  const fast = Math.sin(tick / 2.3 + seed * 3) * 0.16;
  const burst = Math.max(0, Math.sin(tick / 17 + seed * 5)) ** 12 * 1.4;
  return 0.85 + slow + fast + burst;
}

const startTicks = (pid: number) => BigInt(10_000 + pid);

function appDelta(app: DemoApp, tick: number, frozen: boolean): ProcessDelta {
  const load = frozen ? 0 : bump(tick, app.pid % 7);
  const rate = (mibps = 0) => Math.round(mibps * MIB * load);
  const state = frozen ? 'T' : app.cpu > 1 ? 'R' : 'S';
  return {
    key: { pid: app.pid, startTimeTicks: startTicks(app.pid) },
    keyString: makeProcessKeyString(app.pid, startTicks(app.pid)),
    cpu_usage_percent: app.cpu * load,
    rss_bytes: app.rssMib * MIB,
    virtual_bytes: app.rssMib * 4 * MIB,
    disk_read_bps: rate(app.readMibps),
    disk_write_bps: rate(app.writeMibps),
    net_rx_bps: rate(app.rxMibps),
    net_tx_bps: rate(app.txMibps),
    thread_count: app.threads,
    state_code: state.charCodeAt(0),
    state,
  };
}

const ROLES = ['worker', 'api', 'cache', 'agent', 'queue'];
const GROUPS = ['systemd.service', 'docker/web', 'docker/db', null];

function backgroundApp(slot: number): DemoApp {
  const role = ROLES[slot % ROLES.length];
  return {
    pid: FIRST_BACKGROUND_PID + slot * 4,
    name: `${role}-${slot}`,
    cmdline: `${role} --slot ${slot}`,
    user: slot % 5 === 0 ? 'root' : 'developer',
    group: GROUPS[slot % GROUPS.length],
    cpu: (slot % 9) * 0.02,
    rssMib: 8 + (slot % 40),
    threads: 1 + (slot % 16),
  };
}

const ALL_APPS: readonly DemoApp[] = [
  ...APPS,
  ...Array.from({ length: BACKGROUND_PROCESSES }, (_, slot) => backgroundApp(slot)),
];

/** As in the Rust mock: another user's process, whose readings are withheld. */
function withhold(delta: ProcessDelta): ProcessDelta {
  return {
    ...delta,
    cpu_usage_percent: 0,
    rss_bytes: 0,
    virtual_bytes: 0,
    disk_read_bps: 0,
    disk_write_bps: 0,
    thread_count: 0,
    state_code: '?'.charCodeAt(0),
    state: '?',
  };
}

function describe(app: DemoApp): StaticProcessInfo {
  return {
    key: { pid: app.pid, startTimeTicks: startTicks(app.pid) },
    keyString: makeProcessKeyString(app.pid, startTicks(app.pid)),
    parent_pid: 1,
    name: app.name,
    exe_path: `/usr/bin/${app.name}`,
    cmdline: app.cmdline,
    user: app.user,
    group_or_container: app.group,
  };
}

export function createDemoSnapshot(
  tick: number,
  suspendedPids: ReadonlySet<number>,
  killedPids: ReadonlySet<number>,
): DecodedSystemSnapshot {
  const alive = ALL_APPS.filter((app) => !killedPids.has(app.pid));
  const processes = alive.map((app, index) => {
    const delta = appDelta(app, tick, suspendedPids.has(app.pid));
    const isWithheld = index >= APPS.length && index % WITHHELD_EVERY === 0;
    return isWithheld ? withhold(delta) : delta;
  });
  const cores = Array.from({ length: CORES }, (_, core) =>
    Math.min(100, (20 + ((core * 7) % 20)) * bump(tick, core)),
  );
  const memUsed = (18.4 + 0.9 * Math.sin(tick / 30)) * GIB;

  return {
    capabilities: {
      can_read_all_processes: true,
      has_per_pid_network: true,
      has_socket_table: true,
      can_suspend_resume: true,
      has_system_cpu: true,
      privilege_mode: 'StandardUser',
    },
    system: {
      uptime_secs: 100_800 + Math.floor(tick / 2),
      cpu_total_percent: cores.reduce((sum, value) => sum + value, 0) / CORES,
      cpu_per_core_percent: cores,
      mem_total_bytes: 64 * GIB,
      mem_used_bytes: memUsed,
      mem_available_bytes: 64 * GIB - memUsed,
      swap_total_bytes: 8 * GIB,
      swap_used_bytes: 0.4 * GIB,
      temp_celsius: 54.5,
    },
    processes,
    new_static_procs: tick === 0 ? ALL_APPS.map(describe) : [],
    dead_keys: [],
  };
}

export function createDemoDetails(pid: number): ProcessDetails {
  return {
    sockets: [
      { protocol: 'Tcp', local_addr: `127.0.0.1:${20_000 + (pid % 9000)}`, remote_addr: null, state: 'Listen' },
      { protocol: 'Tcp', local_addr: '192.0.2.1:50312', remote_addr: '198.51.100.7:443', state: 'Established' },
      { protocol: 'Tcp', local_addr: '192.0.2.1:50318', remote_addr: '203.0.113.24:443', state: 'Established' },
      { protocol: 'Udp', local_addr: '0.0.0.0:5353', remote_addr: null, state: null },
    ],
    threads: Array.from({ length: 1 + (pid % 16) }, (_, index) => ({
      tid: pid * 100 + index,
      state_code: 83,
      cpu_time_ms: Math.round(9_000 / (index + 1)),
    })),
  };
}
