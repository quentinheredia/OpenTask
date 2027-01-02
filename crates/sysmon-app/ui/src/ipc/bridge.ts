import { Channel, invoke } from '@tauri-apps/api/core';
import { decodeStaticCatalog } from './decoder';
import type {
  DeviceOverview,
  HistoryPayload,
  ProcessActionCommand,
  ProcessDetails,
  StaticProcessInfo,
  Surface,
  Surfaces,
  TelemetryCapabilities,
} from './types';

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
