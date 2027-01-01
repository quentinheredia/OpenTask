import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { App } from '../App';
import type { TelemetryBridge } from '../ipc/bridge';
import type { DeviceOverview, Surfaces } from '../ipc/types';
import { encodeTestSnapshot } from './testHelpers';

const GIB = 1024 ** 3;
const SANDBOXED = 2;
const HELPER = 3;
const BANNER =
  'Enable Shizuku/ADB for live CPU%, full process list, and freeze/terminate.';

const DEVICE: DeviceOverview = {
  ram_total_bytes: 8 * GIB,
  ram_available_bytes: 2 * GIB,
  low_memory: false,
  storage_total_bytes: 128 * GIB,
  storage_available_bytes: 32 * GIB,
  battery_percent: 82,
  battery_charging: true,
  battery_milliamps: 450.5,
  battery_celsius: 31.4,
  thermal_status: 3,
  thermal_headroom: 0.5,
  net_rx_bps: 2 * 1024 * 1024,
  net_tx_bps: 0,
  cpu_mhz: [1804, 2841],
};

const UNREPORTED: DeviceOverview = {
  ...DEVICE,
  battery_percent: null,
  battery_charging: null,
  battery_milliamps: null,
  battery_celsius: null,
  thermal_status: null,
  thermal_headroom: null,
  net_rx_bps: null,
  net_tx_bps: null,
  cpu_mhz: null,
};

/** An Android app whose privilege mode can change while it runs. */
function androidBridge(options: {
  privilegeMode: number;
  device?: DeviceOverview;
  setSurface?: TelemetryBridge['setSurface'];
}) {
  let send: (bytes: Uint8Array) => void = () => undefined;
  const frame = (privilegeMode: number) =>
    encodeTestSnapshot({
      processCount: 1,
      slot0Cpu: 5,
      includeStatic: true,
      hasSystemCpu: privilegeMode === HELPER,
      privilegeMode,
    });
  const getDeviceOverview = vi.fn(() => Promise.resolve(options.device ?? DEVICE));
  const bridge: TelemetryBridge = {
    isTauriRuntime: () => true,
    getCapabilities: () => Promise.reject(new Error('not used')),
    getStaticCatalog: () => Promise.resolve([]),
    getHistory: () => Promise.resolve({ cpu_total_percent: [], mem_used_percent: [] }),
    getProcessDetails: () => Promise.resolve({ sockets: [], threads: [] }),
    subscribeTelemetry: (onFrame) => {
      send = onFrame;
      onFrame(frame(options.privilegeMode));
      return Promise.resolve(() => undefined);
    },
    dispatchProcessAction: () => Promise.resolve(),
    getDeviceOverview,
    getSurfaces: () => Promise.resolve({ card: false, overlay: false }),
    setSurface:
      options.setSurface ??
      ((surface, on) => Promise.resolve({ card: false, overlay: false, [surface]: on } as Surfaces)),
  };
  return {
    bridge,
    getDeviceOverview,
    switchTo: (privilegeMode: number) => act(() => send(frame(privilegeMode))),
  };
}

const settle = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

async function open(bridge: TelemetryBridge) {
  const app = render(<App bridge={bridge} />);
  await settle();
  return app;
}

const card = (name: string) => screen.getByRole('group', { name });

describe('the device overview on Android', () => {
  const originalWidth = window.innerWidth;

  beforeEach(() => {
    vi.useFakeTimers();
    window.innerWidth = 390;
  });
  afterEach(() => {
    vi.useRealTimers();
    window.innerWidth = originalWidth;
  });

  it('opens first without the helper, with a card for each reading', async () => {
    await open(androidBridge({ privilegeMode: SANDBOXED }).bridge);

    expect(card('RAM')).toHaveTextContent('75%');
    expect(card('RAM')).toHaveTextContent('6.00 GiB / 8.00 GiB');
    expect(card('Storage')).toHaveTextContent('75%');
    expect(card('Battery')).toHaveTextContent('82%');
    expect(card('Battery')).toHaveTextContent('31.4 °C');
    expect(card('Battery')).toHaveTextContent('Charging, 451 mA');
    expect(card('Thermal')).toHaveTextContent('Severe');
    expect(card('Network')).toHaveTextContent('↓ 2.0 M/s');
    expect(card('Network')).toHaveTextContent('↑ 0 B/s');
    expect(card('CPU')).toHaveTextContent('n/a');
    expect(card('CPU')).toHaveTextContent('2.84 GHz');
  });

  it('says n/a for what the device does not report', async () => {
    await open(androidBridge({ privilegeMode: SANDBOXED, device: UNREPORTED }).bridge);

    for (const name of ['Battery', 'Thermal', 'Network', 'CPU']) {
      expect(card(name)).toHaveTextContent('n/a');
    }
    expect(document.body.textContent).not.toMatch(/NaN|undefined|null/);
  });

  it('offers the helper once, on the processes view only', async () => {
    await open(androidBridge({ privilegeMode: SANDBOXED }).bridge);
    expect(screen.queryByText(BANNER)).toBeNull();

    fireEvent.click(screen.getByRole('tab', { name: 'Processes' }));
    expect(screen.getAllByText(BANNER)).toHaveLength(1);
    expect(screen.getByRole('searchbox', { name: 'Filter processes' })).toBeInTheDocument();
  });

  it('opens the processes with the helper, and moves there when it connects', async () => {
    const android = androidBridge({ privilegeMode: SANDBOXED });
    await open(android.bridge);
    expect(screen.queryByRole('searchbox')).toBeNull();

    await android.switchTo(HELPER);
    expect(screen.getByRole('searchbox', { name: 'Filter processes' })).toBeInTheDocument();
    expect(screen.queryByText(BANNER)).toBeNull();
  });

  it('stays on the view a person picked when the helper connects', async () => {
    const android = androidBridge({ privilegeMode: SANDBOXED });
    await open(android.bridge);
    fireEvent.click(screen.getByRole('tab', { name: 'Overview' }));

    await android.switchTo(HELPER);
    expect(card('RAM')).toBeInTheDocument();
  });

  it('reads the device only while the overview shows', async () => {
    const { bridge, getDeviceOverview } = androidBridge({ privilegeMode: SANDBOXED });
    const app = await open(bridge);
    await settle(10_000);
    expect(getDeviceOverview.mock.calls.length).toBeGreaterThan(3);

    fireEvent.click(screen.getByRole('tab', { name: 'Processes' }));
    const seen = getDeviceOverview.mock.calls.length;
    await settle(10_000);
    expect(getDeviceOverview).toHaveBeenCalledTimes(seen);

    app.unmount();
    await settle(10_000);
    expect(getDeviceOverview).toHaveBeenCalledTimes(seen);
  });

  it('turns a surface on, and says why one stayed off', async () => {
    const setSurface = vi.fn<TelemetryBridge['setSurface']>((surface) =>
      surface === 'card'
        ? Promise.resolve({ card: true, overlay: false })
        : Promise.reject('sysmon may not draw over other apps.'),
    );
    await open(androidBridge({ privilegeMode: SANDBOXED, setSurface }).bridge);

    const cardSwitch = screen.getByRole('switch', { name: 'Lock screen card' });
    expect(cardSwitch).not.toBeChecked();
    fireEvent.click(cardSwitch);
    await settle();
    expect(setSurface).toHaveBeenCalledWith('card', true);
    expect(cardSwitch).toBeChecked();

    const overlaySwitch = screen.getByRole('switch', { name: 'Floating overlay' });
    fireEvent.click(overlaySwitch);
    await settle();
    expect(overlaySwitch).not.toBeChecked();
    expect(screen.getByRole('alert')).toHaveTextContent('sysmon may not draw over other apps.');
  });

  it('does not exist on a desktop', async () => {
    const { bridge, getDeviceOverview } = androidBridge({ privilegeMode: 0 });
    await open(bridge);
    expect(screen.queryByRole('tab')).toBeNull();
    expect(getDeviceOverview).not.toHaveBeenCalled();
  });
});
