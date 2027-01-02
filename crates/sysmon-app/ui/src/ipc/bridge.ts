import { Channel, invoke } from '@tauri-apps/api/core';
import { decodeStaticCatalog } from './decoder';
import type {
  DecodedSystemSnapshot,
  DeviceOverview,
  HistoryPayload,
  ProcessActionCommand,
  ProcessDelta,
  ProcessDetails,
  StaticProcessInfo,
  Surface,
  Surfaces,
  TelemetryCapabilities,
} from './types';
import { makeProcessKeyString } from './decoder';

export interface TelemetryBridge {
  isTauriRuntime(): boolean;
  getCapabilities(): Promise<TelemetryCapabilities>;
  getStaticCatalog(): Promise<StaticProcessInfo[]>;
  getHistory(): Promise<HistoryPayload>;
  getProcessHistory?(
    pid: number,
    startTimeTicks: bigint,
  ): Promise<import('./types').ProcessHistoryDto | null>;
  getProcessDetails(pid: number, startTimeTicks: bigint): Promise<ProcessDetails>;
  subscribeTelemetry(onFrame: (bytes: Uint8Array) => void): Promise<() => void>;
  dispatchProcessAction(
    pid: number,
    startTimeTicks: bigint,
    action: ProcessActionCommand,
  ): Promise<void>;
  /** `null` on anything but Android. */
  getDeviceOverview(): Promise<DeviceOverview | null>;
  /** `null` on anything but Android. */
  getSurfaces(): Promise<Surfaces | null>;
  /** Rejects with the reason when the person does not allow it. */
  setSurface(surface: Surface, on: boolean): Promise<Surfaces>;
}

function hasTauriInternals(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in (window as unknown as Record<string, unknown>)
  );
}

function toUint8Array(payload: ArrayBuffer | Uint8Array | number[]): Uint8Array {
  if (payload instanceof Uint8Array) {
    return payload;
  }
  if (payload instanceof ArrayBuffer) {
    return new Uint8Array(payload);
  }
  return new Uint8Array(payload);
}

export const tauriBridge: TelemetryBridge = {
  isTauriRuntime: hasTauriInternals,

  async getCapabilities(): Promise<TelemetryCapabilities> {
    return invoke<TelemetryCapabilities>('get_capabilities');
  },

  async getStaticCatalog(): Promise<StaticProcessInfo[]> {
    const raw = await invoke<ArrayBuffer | number[]>('get_static_catalog');
    return decodeStaticCatalog(toUint8Array(raw));
  },

  async getHistory(): Promise<HistoryPayload> {
    return invoke<HistoryPayload>('get_history');
  },

  async getProcessHistory(
    pid: number,
    startTimeTicks: bigint,
  ): Promise<import('./types').ProcessHistoryDto | null> {
    return invoke<import('./types').ProcessHistoryDto | null>('get_process_history', {
      pid,
      startTimeTicks: startTimeTicks.toString(),
    });
  },

  async getProcessDetails(pid: number, startTimeTicks: bigint): Promise<ProcessDetails> {
    return invoke<ProcessDetails>('get_process_details', {
      pid,
      startTimeTicks: startTimeTicks.toString(),
    });
  },

  async subscribeTelemetry(onFrame: (bytes: Uint8Array) => void): Promise<() => void> {
    const channel = new Channel<ArrayBuffer | number[]>();
    let active = true;
    channel.onmessage = (payload) => {
      if (!active) {
        return;
      }
      onFrame(toUint8Array(payload));
    };
    await invoke('subscribe_telemetry', { channel });
    return () => {
      active = false;
    };
  },

  async dispatchProcessAction(
    pid: number,
    startTimeTicks: bigint,
    action: ProcessActionCommand,
  ): Promise<void> {
    await invoke('dispatch_process_action', {
      pid,
      startTimeTicks: startTimeTicks.toString(),
      action,
    });
  },

  async getDeviceOverview(): Promise<DeviceOverview | null> {
    return invoke<DeviceOverview | null>('get_device_overview');
  },

  async getSurfaces(): Promise<Surfaces | null> {
    return invoke<Surfaces | null>('get_surfaces');
  },

  async setSurface(surface: Surface, on: boolean): Promise<Surfaces> {
    return invoke<Surfaces>('set_surface', { surface, on });
  },
};

/** Made-up inspector data for running Vite outside Tauri. */
export function createBrowserMockDetails(pid: number): ProcessDetails {
  return {
    sockets: [
      { protocol: 'Tcp', local_addr: `127.0.0.1:${20_000 + pid}`, remote_addr: null, state: 'Listen' },
      {
        protocol: 'Tcp',
        local_addr: `192.0.2.1:${30_000 + pid}`,
        remote_addr: '198.51.100.7:443',
        state: 'Established',
      },
    ],
    threads: Array.from({ length: 1 + (pid % 16) }, (_, index) => ({
      tid: pid * 100 + index,
      state_code: 83,
      cpu_time_ms: Math.round(9_000 / (index + 1)),
    })),
  };
}

/**
 * Deterministic standalone-browser mock generator used only when running Vite outside Tauri.
 */
export function createBrowserMockSnapshot(
  tick: number,
  suspendedPids: ReadonlySet<number>,
  killedPids: ReadonlySet<number>,
): DecodedSystemSnapshot {
  const count = 800;
  const spikeSlot = Math.floor(tick / 40) % count;
  const processes: ProcessDelta[] = [];
  const newStatic: StaticProcessInfo[] = [];

  for (let slot = 0; slot < count; slot += 1) {
    const pid = 1000 + slot * 4;
    if (killedPids.has(pid)) {
      continue;
    }
    const startTimeTicks = BigInt(10_000 + slot);
    const keyString = makeProcessKeyString(pid, startTimeTicks);
    const isFrozen = suspendedPids.has(pid);
    const isSpike = slot === spikeSlot && tick % 40 < 6;
    const period = 40 + (slot % 120);
    const wave = 12 + 10 * Math.sin((tick * 2 * Math.PI) / period + slot);
    const cpu = isFrozen ? 0 : isSpike ? 95.0 : Math.max(0.1, Number(wave.toFixed(1)));

    // As in the Rust mock: another user's process, whose readings are withheld.
    const isWithheld = slot % 10 === 9;
    const state = isWithheld ? '?' : isFrozen ? 'T' : isSpike ? 'R' : 'S';
    processes.push({
      key: { pid, startTimeTicks },
      keyString,
      cpu_usage_percent: isWithheld ? 0 : cpu,
      rss_bytes: isWithheld ? 0 : (16 + (slot % 256)) * 1024 * 1024,
      virtual_bytes: isWithheld ? 0 : (128 + (slot % 512)) * 1024 * 1024,
      disk_read_bps: isFrozen || isWithheld ? 0 : ((slot * 131 + tick * 17) % 50) * 1024,
      disk_write_bps: isFrozen || isWithheld ? 0 : ((slot * 73 + tick * 11) % 30) * 1024,
      net_rx_bps: 0,
      net_tx_bps: 0,
      thread_count: isWithheld ? 0 : 1 + (slot % 16),
      state_code: state.charCodeAt(0),
      state,
    });

    if (tick === 0) {
      const roles = ['worker', 'api', 'db', 'cache', 'agent'];
      const groups = ['mock/systemd.service', 'mock/docker-web', 'mock/docker-db', null];
      newStatic.push({
        key: { pid, startTimeTicks },
        keyString,
        parent_pid: 1,
        name: `mock-${roles[slot % roles.length]}-${slot}`,
        exe_path: `/usr/local/bin/mock-${roles[slot % roles.length]}`,
        cmdline: `mock-${roles[slot % roles.length]} --slot ${slot}`,
        user: slot % 5 === 0 ? 'root' : 'sysmon',
        group_or_container: groups[slot % groups.length],
      });
    }
  }

  return {
    capabilities: {
      can_read_all_processes: true,
      has_per_pid_network: false,
      has_socket_table: true,
      can_suspend_resume: true,
      has_system_cpu: true,
      privilege_mode: 'StandardUser',
    },
    system: {
      uptime_secs: 3600 + Math.floor(tick * 0.5),
      cpu_total_percent: Number((22 + 14 * Math.sin(tick / 10)).toFixed(1)),
      cpu_per_core_percent: Array.from({ length: 8 }, (_, idx) =>
        Number((18 + 20 * Math.abs(Math.sin(tick / 8 + idx))).toFixed(1)),
      ),
      mem_total_bytes: 16 * 1024 * 1024 * 1024,
      mem_used_bytes: Math.round((8.4 + 0.8 * Math.sin(tick / 15)) * 1024 * 1024 * 1024),
      mem_available_bytes: 7 * 1024 * 1024 * 1024,
      swap_total_bytes: 4 * 1024 * 1024 * 1024,
      swap_used_bytes: 256 * 1024 * 1024,
      temp_celsius: 54.5,
    },
    processes,
    new_static_procs: newStatic,
    dead_keys: [],
  };
}

