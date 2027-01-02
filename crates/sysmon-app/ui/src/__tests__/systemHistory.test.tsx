import { render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import type { TelemetryBridge } from '../ipc/bridge';
import { decodeSystemSnapshot } from '../ipc/decoder';
import { TelemetryStore } from '../store/telemetryStore';
import { encodeTestSnapshot } from './testHelpers';

function frameBytes(hasSystemCpu: boolean): Uint8Array {
  return encodeTestSnapshot({ processCount: 1, slot0Cpu: 5, includeStatic: true, hasSystemCpu });
}

function bridgeSending(bytes: Uint8Array): TelemetryBridge {
  return {
    isTauriRuntime: () => true,
    getCapabilities: () => Promise.reject(new Error('not used')),
    getStaticCatalog: () => Promise.resolve([]),
    getHistory: () => Promise.resolve({ cpu_total_percent: [], mem_used_percent: [50] }),
    getProcessDetails: () => Promise.reject(new Error('not used')),
    subscribeTelemetry: (onFrame) => {
      onFrame(bytes);
      return Promise.resolve(() => undefined);
    },
    dispatchProcessAction: () => Promise.resolve(),
    getDeviceOverview: () => Promise.resolve(null),
    getSurfaces: () => Promise.resolve(null),
    setSurface: () => Promise.reject(new Error('not used')),
  };
}

describe('system history and unmeasured CPU', () => {
  it('holds only measured samples, without leading zeros', () => {
    const store = new TelemetryStore();
    expect(store.getViewState().cpuHistory).toEqual([]);

    store.seedHistory({ cpu_total_percent: [10, 20], mem_used_percent: [30, 40] });
    expect(store.getViewState().cpuHistory).toEqual([10, 20]);
    expect(store.getViewState().memHistory).toEqual([30, 40]);
  });

  it('hands out a new history array per frame, so sparklines redraw', () => {
    const store = new TelemetryStore();
    const snapshot = decodeSystemSnapshot(frameBytes(true));
    store.ingestSnapshot(snapshot, 0);
    const before = store.getViewState().cpuHistory;
    store.ingestSnapshot(snapshot, 500);

    expect(store.getViewState().cpuHistory).not.toBe(before);
    expect(store.getViewState().cpuHistory).toEqual([33.5, 33.5]);
  });

  it('records no CPU sample when the probe cannot measure it', () => {
    const store = new TelemetryStore();
    store.ingestSnapshot(decodeSystemSnapshot(frameBytes(false)), 0);
    expect(store.getViewState().cpuHistory).toEqual([]);
    expect(store.getViewState().memHistory).toEqual([50]);
  });

  it('shows n/a instead of 0% when system CPU is not measured', async () => {
    render(<App bridge={bridgeSending(frameBytes(false))} />);
    await waitFor(() => expect(screen.getByText('Not measured')).toBeInTheDocument());
    expect(screen.getByTestId('system-cpu')).toHaveTextContent('n/a');
  });

  it('shows the percentage when system CPU is measured', async () => {
    render(<App bridge={bridgeSending(frameBytes(true))} />);
    await waitFor(() => expect(screen.getByTestId('system-cpu')).toHaveTextContent('33.5%'));
  });
});
