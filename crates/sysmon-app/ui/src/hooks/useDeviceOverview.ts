import { useEffect, useState } from 'react';
import type { TelemetryBridge } from '../ipc/bridge';
import type { DeviceOverview } from '../ipc/types';

/** Android refreshes some of these at most once a second. */
const REFRESH_MS = 2_000;

/** Reads the device every 2 seconds for as long as the component is mounted. */
export function useDeviceOverview(bridge: TelemetryBridge): {
  device: DeviceOverview | null;
  error: string | null;
} {
  const [device, setDevice] = useState<DeviceOverview | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    let timer: number | undefined;
    const read = async () => {
      try {
        const now = await bridge.getDeviceOverview();
        if (!disposed) {
          setDevice(now);
          setError(null);
        }
      } catch (err) {
        if (!disposed) {
          setError(err instanceof Error ? err.message : String(err));
        }
      }
      if (!disposed) {
        timer = window.setTimeout(() => void read(), REFRESH_MS);
      }
    };
    void read();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [bridge]);

  return { device, error };
}
