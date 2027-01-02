import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { DeviceOverviewPage } from './components/DeviceOverviewPage';
import { InspectorDrawer } from './components/InspectorDrawer';
import { MobileTelemetrySheet } from './components/MobileTelemetrySheet';
import { ProcessCards } from './components/ProcessCards';
import { ProcessTable, type SortDirection, type SortField } from './components/ProcessTable';
import { SparklineCanvas } from './components/SparklineCanvas';
import { TimeTravelScrubber } from './components/TimeTravelScrubber';
import { Toasts } from './components/Toasts';
import { useProcessDetails, type FetchProcessDetails } from './hooks/useProcessDetails';
import { useToasts } from './hooks/useToasts';
import {
  createBrowserMockDetails,
  createBrowserMockSnapshot,
  tauriBridge,
  type TelemetryBridge,
} from './ipc/bridge';
import { decodeSystemSnapshot } from './ipc/decoder';
import type { MergedProcessRow, ProcessActionCommand } from './ipc/types';
import { TelemetryStore, type TelemetryViewState } from './store/telemetryStore';
import { cpuSeverityClass, formatBytes, formatUptime } from './utils/format';
import { describeActionFailure, isAndroid, PRIVILEGE_LABELS } from './utils/privilege';

const MOBILE_BREAKPOINT_PX = 768;

type View = 'Overview' | 'Processes';

interface AppProps {
  bridge?: TelemetryBridge;
}

export function App({ bridge = tauriBridge }: AppProps) {
  const storeRef = useRef<TelemetryStore | null>(null);
  if (storeRef.current === null) {
    storeRef.current = new TelemetryStore();
  }
  const store = storeRef.current;

  const [view, setView] = useState<TelemetryViewState>(() => store.getViewState());
  const [searchQuery, setSearchQuery] = useState('');
  const [groupByContainer, setGroupByContainer] = useState(false);
  const [sortField, setSortField] = useState<SortField>('cpu');
  const [sortDirection, setSortDirection] = useState<SortDirection>('desc');
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [pickedView, setPickedView] = useState<View | null>(null);
  const [streamError, setStreamError] = useState<string | null>(null);
  const toasts = useToasts();
  const [isMobile, setIsMobile] = useState<boolean>(() =>
    typeof window !== 'undefined' ? window.innerWidth < MOBILE_BREAKPOINT_PX : false,
  );

  const mockSuspendedRef = useRef<Set<number>>(new Set());
  const mockKilledRef = useRef<Set<number>>(new Set());

  useEffect(() => {
    const handleResize = () => {
      setIsMobile(window.innerWidth < MOBILE_BREAKPOINT_PX);
    };
    window.addEventListener('resize', handleResize);
    return () => window.removeEventListener('resize', handleResize);
  }, []);

  useEffect(() => {
    let disposed = false;
    let unsubscribe: (() => void) | null = null;
    let mockTimer: number | null = null;

    const startStream = async () => {
      if (bridge.isTauriRuntime()) {
        try {
          unsubscribe = await bridge.subscribeTelemetry((bytes) => {
            if (disposed) {
              return;
            }
            const decoded = decodeSystemSnapshot(bytes);
            store.ingestSnapshot(decoded);
            setView(store.getViewState());
          });
          const [catalog, history] = await Promise.all([
            bridge.getStaticCatalog(),
            bridge.getHistory(),
          ]);
          if (!disposed) {
            store.seedStaticCatalog(catalog);
            store.seedHistory(history);
            setView(store.getViewState());
          }
        } catch (err) {
          if (!disposed) {
            setStreamError(err instanceof Error ? err.message : String(err));
          }
        }
      } else {
        let tick = 0;
        const emit = () => {
          if (disposed) {
            return;
          }
          const snap = createBrowserMockSnapshot(
            tick,
            mockSuspendedRef.current,
            mockKilledRef.current,
          );
          tick += 1;
          store.ingestSnapshot(snap);
          setView(store.getViewState());
        };
        emit();
        mockTimer = window.setInterval(emit, 500);
      }
    };

    void startStream();

    return () => {
      disposed = true;
      if (unsubscribe) {
        unsubscribe();
      }
      if (mockTimer !== null) {
        window.clearInterval(mockTimer);
      }
    };
  }, [bridge, store]);

  const filteredRows = useMemo(() => {
    const needle = searchQuery.trim().toLowerCase();
    if (!needle) {
      return view.rows;
    }
    return view.rows.filter(
      (r) =>
        r.name.toLowerCase().includes(needle) ||
        String(r.pid).includes(needle) ||
        (r.groupOrContainer?.toLowerCase().includes(needle) ?? false),
    );
  }, [view.rows, searchQuery]);

  const selectedRow = useMemo(() => {
    if (!selectedKey) {
      return null;
    }
    return view.rows.find((r) => r.keyString === selectedKey) ?? null;
  }, [view.rows, selectedKey]);

  const fetchDetails = useCallback<FetchProcessDetails>(
    (pid, startTimeTicks) =>
      bridge.isTauriRuntime()
        ? bridge.getProcessDetails(pid, startTimeTicks)
        : Promise.resolve(createBrowserMockDetails(pid)),
    [bridge],
  );
  const details = useProcessDetails(fetchDetails, selectedRow, !view.isScrubbing);

  const handleSortChange = (field: SortField) => {
    if (sortField === field) {
      setSortDirection((prev) => (prev === 'desc' ? 'asc' : 'desc'));
    } else {
      setSortField(field);
      setSortDirection(field === 'name' || field === 'pid' ? 'asc' : 'desc');
    }
  };

  const handleAction = async (row: MergedProcessRow, action: ProcessActionCommand) => {
    const { pid } = row;
    if (!bridge.isTauriRuntime()) {
      if (action === 'suspend') {
        mockSuspendedRef.current.add(pid);
      } else if (action === 'resume') {
        mockSuspendedRef.current.delete(pid);
      } else if (action === 'terminate' || action === 'kill') {
        mockKilledRef.current.add(pid);
      }
      return;
    }
    try {
      await bridge.dispatchProcessAction(pid, row.startTimeTicks, action);
    } catch (err) {
      const target = `${row.name} (PID ${pid})`;
      const mode = view.capabilities?.privilege_mode ?? 'StandardUser';
      toasts.show(describeActionFailure(action, target, err, mode));
    }
  };

  const privilegeMode = view.capabilities?.privilege_mode;
  const cpuPct = view.system?.cpu_total_percent ?? 0;
  const cpuMeasured = view.capabilities?.has_system_cpu ?? false;
  const memUsed = view.system?.mem_used_bytes ?? 0;
  const memTotal = view.system?.mem_total_bytes ?? 0;
  const memPct = memTotal > 0 ? (memUsed / memTotal) * 100 : 0;
  const cpuSev = cpuSeverityClass(cpuPct);
  const onAndroid = isAndroid(privilegeMode);
  const sandboxed = privilegeMode === 'AndroidSandboxed';
  // Without the helper there is one process to list, so the device comes first.
  const shownView = onAndroid ? (pickedView ?? (sandboxed ? 'Overview' : 'Processes')) : 'Processes';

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

      {onAndroid ? (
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
      ) : null}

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
              store.scrubToSeconds(secs);
              setView(store.getViewState());
            }}
            onReturnLive={() => {
              store.returnToLive();
              setView(store.getViewState());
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

          <main className="main-workspace">
            {isMobile ? (
              <>
                <ProcessCards
                  rows={filteredRows}
                  onAction={(row, action) => void handleAction(row, action)}
                  onSelectCard={(row) => setSelectedKey(row.keyString)}
                />
                <MobileTelemetrySheet
                  row={selectedRow}
                  hasPerPidNet={view.capabilities?.has_per_pid_network ?? false}
                  details={details}
                  onAction={(row, action) => void handleAction(row, action)}
                  onClose={() => setSelectedKey(null)}
                />
              </>
            ) : (
              <>
                <ProcessTable
                  rows={filteredRows}
                  capabilities={view.capabilities}
                  selectedKey={selectedKey}
                  groupByContainer={groupByContainer}
                  sortField={sortField}
                  sortDirection={sortDirection}
                  onSortChange={handleSortChange}
                  onSelectRow={(row) => setSelectedKey(row.keyString)}
                />
                <InspectorDrawer
                  row={selectedRow}
                  hasPerPidNet={view.capabilities?.has_per_pid_network ?? false}
                  details={details}
                  onAction={(row, action) => void handleAction(row, action)}
                  onClose={() => setSelectedKey(null)}
                />
              </>
            )}
          </main>
        </>
      )}

      <Toasts toasts={toasts.toasts} onDismiss={toasts.dismiss} />
    </div>
  );
}

export default App;

