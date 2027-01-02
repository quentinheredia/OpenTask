import type { ReactNode } from 'react';
import { useDeviceOverview } from '../hooks/useDeviceOverview';
import type { TelemetryBridge } from '../ipc/bridge';
import { formatBytes, formatRate } from '../utils/format';
import { SurfaceSwitches } from './SurfaceSwitches';

const THERMAL_NAMES = ['Normal', 'Light', 'Moderate', 'Severe', 'Critical', 'Emergency', 'Shutdown'];
/** From here on Android slows the phone down noticeably. */
const THERMAL_SEVERE = 3;

interface DeviceOverviewPageProps {
  bridge: TelemetryBridge;
  /** `null` while nothing measures it, which without the helper is always. */
  cpuPercent: number | null;
}

export function DeviceOverviewPage({ bridge, cpuPercent }: DeviceOverviewPageProps) {
  const { device, error } = useDeviceOverview(bridge);

  return (
    <main className="device-page">
      {error ? <p role="alert">{error}</p> : null}
      {device ? (
        <div className="device-grid">
          <UsageCard name="RAM" total={device.ram_total_bytes} available={device.ram_available_bytes}>
            {device.low_memory ? 'Low: Android is closing apps' : null}
          </UsageCard>
          <UsageCard
            name="Storage"
            total={device.storage_total_bytes}
            available={device.storage_available_bytes}
          />
          <DeviceCard name="Battery" value={orNotReported(device.battery_percent, (v) => `${v}%`)}>
            <div>{orNotReported(device.battery_celsius, (v) => `${v.toFixed(1)} °C`)}</div>
            <div>{describeCurrent(device.battery_charging, device.battery_milliamps)}</div>
          </DeviceCard>
          <DeviceCard
            name="Thermal"
            value={orNotReported(device.thermal_status, (v) => THERMAL_NAMES[v] ?? `Status ${v}`)}
            severe={(device.thermal_status ?? 0) >= THERMAL_SEVERE}
          >
            {orNotReported(
              device.thermal_headroom,
              (v) => `At ${Math.round(v * 100)}% of severe throttling`,
              'Headroom n/a',
            )}
          </DeviceCard>
          <DeviceCard name="Network" value={`↓ ${orNotReported(device.net_rx_bps, formatRate)}`}>
            <span className="num">↑ {orNotReported(device.net_tx_bps, formatRate)}</span>
          </DeviceCard>
          <DeviceCard name="CPU" value={orNotReported(cpuPercent, (v) => `${v.toFixed(1)}%`)}>
            {orNotReported(
              device.cpu_mhz,
              (clocks) => `Fastest core ${(Math.max(...clocks) / 1000).toFixed(2)} GHz`,
              'Clock n/a',
            )}
          </DeviceCard>
        </div>
      ) : null}
      <SurfaceSwitches bridge={bridge} />
    </main>
  );
}

function orNotReported<T>(value: T | null, describe: (value: T) => string, otherwise = 'n/a') {
  return value === null ? otherwise : describe(value);
}

function describeCurrent(charging: boolean | null, milliamps: number | null): string {
  const state = charging === null ? 'State n/a' : charging ? 'Charging' : 'On battery';
  return milliamps === null ? state : `${state}, ${Math.round(milliamps)} mA`;
}

interface DeviceCardProps {
  name: string;
  value: string;
  severe?: boolean;
  children?: ReactNode;
}

function DeviceCard({ name, value, severe = false, children }: DeviceCardProps) {
  return (
    <div className="metric-card" role="group" aria-label={name}>
      <div className="metric-card__head">{name}</div>
      <div className={`metric-card__value num ${severe ? 'metric-card__value--crit' : ''}`}>{value}</div>
      <div className="device-note num">{children}</div>
    </div>
  );
}

function UsageCard({
  name,
  total,
  available,
  children,
}: {
  name: string;
  total: number;
  available: number;
  children?: ReactNode;
}) {
  const used = total - available;
  const percent = total > 0 ? Math.round((used / total) * 100) : 0;
  return (
    <DeviceCard name={name} value={`${percent}%`}>
      <div className="device-bar" style={{ marginBottom: '6px' }}>
        <div className="device-bar__fill" style={{ width: `${percent}%` }} />
      </div>
      <div>
        {formatBytes(used)} / {formatBytes(total)}
      </div>
      {children}
    </DeviceCard>
  );
}
