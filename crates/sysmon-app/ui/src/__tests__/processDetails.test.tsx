import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));

import { App } from '../App';
import { InspectorDrawer } from '../components/InspectorDrawer';
import { MobileTelemetrySheet } from '../components/MobileTelemetrySheet';
import { tauriBridge, type TelemetryBridge } from '../ipc/bridge';
import { decodeSystemSnapshot } from '../ipc/decoder';
import type { MergedProcessRow, ProcessDetails } from '../ipc/types';
import { TelemetryStore } from '../store/telemetryStore';
import { encodeTestSnapshot, openProcesses } from './testHelpers';

const DETAILS: ProcessDetails = {
  sockets: [
    { protocol: 'Tcp', local_addr: '127.0.0.1:8080', remote_addr: null, state: 'Listen' },
    {
      protocol: 'Tcp6',
      local_addr: '[::1]:50000',
      remote_addr: '[::1]:443',
      state: 'Established',
    },
    { protocol: 'Udp', local_addr: '0.0.0.0:53', remote_addr: null, state: null },
  ],
  threads: [
    { tid: 4242, state_code: 82, cpu_time_ms: 61_500 },
    { tid: 4243, state_code: 83, cpu_time_ms: 40 },
  ],
};

const FRAME = encodeTestSnapshot({ processCount: 1, slot0Cpu: 5, includeStatic: true });

function sampleRow(): MergedProcessRow {
  const store = new TelemetryStore();
  store.ingestSnapshot(decodeSystemSnapshot(FRAME), 0);
  return store.getViewState().rows[0];
}

function fakeBridge(getProcessDetails: TelemetryBridge['getProcessDetails']): TelemetryBridge {
  return {
    isTauriRuntime: () => true,
    getCapabilities: () => Promise.reject(new Error('not used')),
    getStaticCatalog: () => Promise.resolve([]),
    getHistory: () => Promise.resolve({ cpu_total_percent: [], mem_used_percent: [] }),
    getProcessDetails,
    subscribeTelemetry: (onFrame) => {
      onFrame(FRAME);
      return Promise.resolve(() => undefined);
    },
    dispatchProcessAction: () => Promise.resolve(),
    getDeviceOverview: () => Promise.resolve(null),
    getSurfaces: () => Promise.resolve(null),
    setSurface: () => Promise.reject(new Error('not used')),
  };
}

const noop = () => undefined;

describe('process details', () => {
  const originalWidth = window.innerWidth;

  beforeEach(() => {
    window.innerWidth = 1280;
  });
  afterEach(() => {
    window.innerWidth = originalWidth;
    vi.useRealTimers();
    invoke.mockReset();
  });

  it.each([
    ['drawer', InspectorDrawer],
    ['mobile sheet', MobileTelemetrySheet],
  ])('lists sockets and threads in the %s', (_name, Panel) => {
    render(
      <Panel
        row={sampleRow()}
        hasPerPidNet={false}
        details={{ status: 'ready', details: DETAILS }}
        onAction={noop}
        onClose={noop}
      />,
    );

    const sockets = screen.getAllByTestId('socket-row');
    expect(sockets).toHaveLength(3);
    expect(sockets[0]).toHaveTextContent('TCP');
    expect(sockets[0]).toHaveTextContent('127.0.0.1:8080');
    expect(sockets[0]).toHaveTextContent('Listen');
    expect(sockets[1]).toHaveTextContent('[::1]:443');
    const threads = screen.getAllByTestId('thread-row');
    expect(threads).toHaveLength(2);
    expect(threads[0]).toHaveTextContent('4242');
    expect(threads[0]).toHaveTextContent('RUN');
    expect(threads[0]).toHaveTextContent('1m 1.5s');
    expect(screen.queryByText(/Not available yet/i)).toBeNull();
  });

  it('tells unreadable sockets apart from having none', () => {
    const panel = (sockets: ProcessDetails['sockets']) => (
      <InspectorDrawer
        row={sampleRow()}
        hasPerPidNet={false}
        details={{ status: 'ready', details: { ...DETAILS, sockets } }}
        onAction={noop}
        onClose={noop}
      />
    );
    const { rerender } = render(panel(null));
    expect(screen.getByText(/needs elevated privileges/i)).toBeInTheDocument();
    rerender(panel([]));
    expect(screen.getByText(/No open sockets/i)).toBeInTheDocument();
  });

  it('fetches the selected process, keeps it fresh, and stops when closed', async () => {
    vi.useFakeTimers();
    const getProcessDetails = vi.fn(() => Promise.resolve(DETAILS));
    render(<App bridge={fakeBridge(getProcessDetails)} />);
    await act(() => vi.advanceTimersByTimeAsync(0));
    openProcesses();
    expect(getProcessDetails).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('process-row'));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(getProcessDetails).toHaveBeenCalledWith(1000, 10000n);
    expect(screen.getAllByTestId('socket-row')).toHaveLength(3);

    await act(() => vi.advanceTimersByTimeAsync(2000));
    expect(getProcessDetails).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await act(() => vi.advanceTimersByTimeAsync(10_000));
    expect(getProcessDetails).toHaveBeenCalledTimes(2);
  });

  it('shows why details could not be read', async () => {
    render(<App bridge={fakeBridge(() => Promise.reject('pid 1000 has exited'))} />);
    await waitFor(() => expect(screen.getByTestId('system-cpu')).toHaveTextContent('%'));
    openProcesses();
    fireEvent.click(screen.getByTestId('process-row'));
    await waitFor(() => expect(screen.getByText(/pid 1000 has exited/)).toBeInTheDocument());
  });

  it('sends start times exactly, beyond 2^53', async () => {
    const filetime = 134_115_000_000_000_001n;
    invoke.mockResolvedValue(DETAILS);
    await tauriBridge.getProcessDetails(4, filetime);
    expect(invoke).toHaveBeenLastCalledWith('get_process_details', {
      pid: 4,
      startTimeTicks: '134115000000000001',
    });
    await tauriBridge.getProcessHistory?.(4, filetime);
    expect(invoke).toHaveBeenLastCalledWith('get_process_history', {
      pid: 4,
      startTimeTicks: '134115000000000001',
    });
  });
});
