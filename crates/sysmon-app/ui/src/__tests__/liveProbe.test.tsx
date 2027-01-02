import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { TelemetryBridge } from '../ipc/bridge';
import { encodeTestSnapshot } from './testHelpers';

type FrameOptions = Partial<Parameters<typeof encodeTestSnapshot>[0]>;

function bridgeSending(
  options: FrameOptions,
  dispatchProcessAction: TelemetryBridge['dispatchProcessAction'] = () => Promise.resolve(),
): TelemetryBridge {
  const frame = encodeTestSnapshot({
    processCount: 1,
    slot0Cpu: 5,
    includeStatic: true,
    ...options,
  });
  return {
    isTauriRuntime: () => true,
    getCapabilities: () => Promise.reject(new Error('not used')),
    getStaticCatalog: () => Promise.resolve([]),
    getHistory: () => Promise.resolve({ cpu_total_percent: [], mem_used_percent: [] }),
    getProcessDetails: () => Promise.resolve({ sockets: [], threads: [] }),
    subscribeTelemetry: (onFrame) => {
      onFrame(frame);
      return Promise.resolve(() => undefined);
    },
    dispatchProcessAction,
    getDeviceOverview: () => Promise.resolve(null),
    getSurfaces: () => Promise.resolve(null),
    setSurface: () => Promise.reject(new Error('not used')),
  };
}

async function renderApp(bridge: TelemetryBridge) {
  render(<App bridge={bridge} />);
  await act(() => vi.advanceTimersByTimeAsync(0));
}

async function freezeFirstProcess() {
  // Android opens on the device overview.
  const processes = screen.queryByRole('tab', { name: 'Processes' });
  if (processes) {
    fireEvent.click(processes);
  }
  fireEvent.click(screen.getByTestId('process-row'));
  fireEvent.click(screen.getByRole('button', { name: /Freeze/ }));
  await act(() => vi.advanceTimersByTimeAsync(0));
}

describe('running on a live probe', () => {
  const originalWidth = window.innerWidth;

  beforeEach(() => {
    vi.useFakeTimers();
    window.innerWidth = 1280;
  });
  afterEach(() => {
    vi.useRealTimers();
    window.innerWidth = originalWidth;
  });

  it.each([
    [0, 'Standard'],
    [1, 'Elevated'],
    [2, 'Android Sandboxed'],
    [3, 'Android Shizuku/ADB'],
  ])('names privilege mode %i in the header', async (privilegeMode, label) => {
    await renderApp(bridgeSending({ privilegeMode }));
    expect(screen.getByTestId('privilege-badge')).toHaveTextContent(label);
  });

  it('shows a process with an empty name by its PID, and unmeasured network as n/a', async () => {
    await renderApp(bridgeSending({ name: '' }));
    const row = screen.getByTestId('process-row');
    expect(row).toHaveTextContent('pid-1000');
    expect(row).toHaveTextContent('n/a');
    expect(document.body.textContent).not.toMatch(/NaN|undefined|Infinity/);
  });

  it.each([
    [0, /Run sysmon as administrator or root/],
    [1, /protects this process/],
    [2, /Shizuku or ADB/],
  ])('explains a refused action in privilege mode %i', async (privilegeMode, hint) => {
    const refuse = () =>
      Promise.reject({ kind: 'PermissionDenied', message: 'Operation not permitted (os error 1)' });
    await renderApp(bridgeSending({ privilegeMode }, refuse));
    await freezeFirstProcess();

    const toast = screen.getByRole('alert');
    expect(toast).toHaveTextContent('Could not freeze mock-worker-0 (PID 1000)');
    expect(toast).toHaveTextContent(/permission denied/i);
    expect(toast).toHaveTextContent(hint);
  });

  it('shows the reason when an action fails for another reason', async () => {
    const fail = () => Promise.reject({ kind: 'Failed', message: 'No such process (os error 3)' });
    await renderApp(bridgeSending({}, fail));
    await freezeFirstProcess();

    const toast = screen.getByRole('alert');
    expect(toast).toHaveTextContent('No such process (os error 3)');
    expect(toast).not.toHaveTextContent(/permission/i);
  });

  it('names the process by its PID and start time', async () => {
    const dispatch = vi.fn(() => Promise.resolve());
    await renderApp(bridgeSending({}, dispatch));
    await freezeFirstProcess();
    expect(dispatch).toHaveBeenCalledWith(1000, 10_000n, 'suspend');
  });

  it('says that a process has exited when its PID was reused', async () => {
    const replaced = () =>
      Promise.reject({ kind: 'ProcessReplaced', message: 'PID 1000 now belongs to another process' });
    await renderApp(bridgeSending({}, replaced));
    await freezeFirstProcess();

    const toast = screen.getByRole('alert');
    expect(toast).toHaveTextContent('Could not freeze mock-worker-0 (PID 1000)');
    expect(toast).toHaveTextContent(/it has exited, and another process now has its PID/);
    expect(toast).not.toHaveTextContent(/permission/i);
  });

  it('lets a toast be dismissed, and removes it by itself after a while', async () => {
    const fail = () => Promise.reject({ kind: 'Failed', message: 'nope' });
    await renderApp(bridgeSending({}, fail));
    await freezeFirstProcess();
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByRole('alert')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: /Freeze/ }));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole('alert')).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(10_000));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  // macOS turned `database` into `Database`. Another name could become
  // another word, which matches nothing.
  it('takes the filter as typed, without autocorrection', async () => {
    await renderApp(bridgeSending({}));

    const filter = screen.getByRole('searchbox', { name: 'Filter processes' });
    expect(filter.getAttribute('autocorrect')).toBe('off');
    expect(filter.getAttribute('autocapitalize')).toBe('off');
    expect(filter.getAttribute('spellcheck')).toBe('false');
  });
});
