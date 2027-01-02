import { useState } from 'react';
import type { FetchProcessDetails } from '../hooks/useProcessDetails';
import type { UpdateStore } from '../hooks/useTelemetry';
import { useIsMobile } from '../hooks/useIsMobile';
import type { TelemetryBridge } from '../ipc/bridge';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import type { TelemetryViewState } from '../store/telemetryStore';
import { cpuSeverityClass, formatBytes, formatUptime } from '../utils/format';
import { PRIVILEGE_LABELS } from '../utils/privilege';
import { DeviceOverviewPage } from './DeviceOverviewPage';
import { ProcessWorkspace } from './ProcessWorkspace';
import { SparklineCanvas } from './SparklineCanvas';
import { TimeTravelScrubber } from './TimeTravelScrubber';

type View = 'Overview' | 'Processes';

interface AndroidShellProps {
  bridge: TelemetryBridge;
  view: TelemetryViewState;
  update: UpdateStore;
  streamError: string | null;
  fetchDetails: FetchProcessDetails;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
}

export function AndroidShell({
  bridge,
  view,
  update,
  streamError,
  fetchDetails,
  onAction,
}: AndroidShellProps) {
  const [searchQuery, setSearchQuery] = useState('');
  const [groupByContainer, setGroupByContainer] = useState(false);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [pickedView, setPickedView] = useState<View | null>(null);
  const isMobile = useIsMobile();

  const privilegeMode = view.capabilities?.privilege_mode;
  const cpuPct = view.system?.cpu_total_percent ?? 0;
  const cpuMeasured = view.capabilities?.has_system_cpu ?? false;
  const memUsed = view.system?.mem_used_bytes ?? 0;
  const memTotal = view.system?.mem_total_bytes ?? 0;
  const memPct = memTotal > 0 ? (memUsed / memTotal) * 100 : 0;
  const cpuSev = cpuSeverityClass(cpuPct);
  const sandboxed = privilegeMode === 'AndroidSandboxed';
  // Without the helper there is one process to list, so the device comes first.
  const shownView = pickedView ?? (sandboxed ? 'Overview' : 'Processes');

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand-group">
          <span className="brand-title">SYSMON</span>
          <span
            className={`badge ${privilegeMode === 'ElevatedAdminOrRoot' ? 'badge--elevated' : ''}`}
            data-testid="privilege-badge"
            title="What sysmon may read and control"
          >
            {privilegeMode ? PRIVILEGE_LABELS[privilegeMode] : 'Connecting'}
          </span>
          <span className="badge num">{view.rows.length} processes</span>
        </div>

        <div className="brand-group">
          <span className="badge num">
            Up {formatUptime(view.system?.uptime_secs ?? 0)}
          </span>
          {view.system?.temp_celsius !== null && view.system?.temp_celsius !== undefined ? (
            <span className="badge num">{view.system.temp_celsius.toFixed(1)} °C</span>
          ) : null}
          <span className={`badge ${view.isScrubbing ? 'badge--scrub' : 'badge--live'}`}>
            {view.isScrubbing ? 'TIME-TRAVEL' : 'STREAMING'}
          </span>
        </div>
      </header>

      <nav className="view-tabs" role="tablist" aria-label="View">
        {(['Overview', 'Processes'] as const).map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            aria-selected={shownView === name}
            className={`btn ${shownView === name ? 'btn--active' : ''}`}
            onClick={() => setPickedView(name)}
          >
            {name}
          </button>
        ))}
      </nav>

      {shownView === 'Overview' ? (
        <DeviceOverviewPage bridge={bridge} cpuPercent={cpuMeasured ? cpuPct : null} />
      ) : (
        <>
          {sandboxed ? (
            <p className="helper-banner">
              Enable Shizuku/ADB for live CPU%, full process list, and freeze/terminate.
            </p>
          ) : null}

          <section className="metrics-grid" aria-label="System Overview">
            <div className="metric-card">
              <div className="metric-card__head">
                <span>TOTAL CPU</span>
                <span className="num">
                  {view.system && cpuMeasured
                    ? `${view.system.cpu_per_core_percent.length} cores`
                    : 'Not measured'}
                </span>
              </div>
              <div
                data-testid="system-cpu"
                className={`metric-card__value num ${
                  cpuSev === 'crit'
                    ? 'metric-card__value--crit'
                    : cpuSev === 'warn'
                      ? 'metric-card__value--warn'
                      : ''
                }`}
              >
                {cpuMeasured ? `${cpuPct.toFixed(1)}%` : 'n/a'}
              </div>
              <SparklineCanvas samples={view.cpuHistory} width={220} height={36} label="Global CPU sparkline" />
            </div>

            <div className="metric-card">
              <div className="metric-card__head">
                <span>MEMORY</span>
                <span className="num">{memPct.toFixed(1)}%</span>
              </div>
              <div className="metric-card__value num">
                {formatBytes(memUsed)} / {formatBytes(memTotal)}
              </div>
              <SparklineCanvas
                samples={view.memHistory}
                width={220}
                height={36}
                strokeColor="#10B981"
                label="Global memory sparkline"
              />
            </div>
          </section>

          <TimeTravelScrubber
            isScrubbing={view.isScrubbing}
            scrubSeconds={view.scrubSeconds}
            ringLength={view.ringLength}
            inspectedFrameSeq={view.inspectedFrameSeq}
            onScrub={(secs) => {
              update((s) => s.scrubToSeconds(secs));
            }}
            onReturnLive={() => {
              update((s) => s.returnToLive());
            }}
          />

          <div className="controls-bar">
            <div className="controls-left">
              <input
                type="search"
                className="search-input"
                placeholder="Filter PID, name, or container..."
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                aria-label="Filter processes"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
              />
              {!isMobile ? (
                <button
                  type="button"
                  className={`btn ${groupByContainer ? 'btn--active' : ''}`}
                  onClick={() => setGroupByContainer((prev) => !prev)}
                >
                  Group by Container/Service
                </button>
              ) : null}
            </div>
            {streamError ? (
              <span className="badge" style={{ color: 'var(--crit)', borderColor: 'var(--crit)' }}>
                {streamError}
              </span>
            ) : null}
          </div>

          <ProcessWorkspace
            view={view}
            searchQuery={searchQuery}
            isMobile={isMobile}
            groupByContainer={groupByContainer}
            selectedKey={selectedKey}
            onSelectKey={setSelectedKey}
            fetchDetails={fetchDetails}
            onAction={onAction}
          />
        </>
      )}
    </div>
  );
}
