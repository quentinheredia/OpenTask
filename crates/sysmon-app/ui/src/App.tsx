import { useCallback, useEffect, useMemo, useState } from 'react';
import { InspectorDrawer } from './components/InspectorDrawer';
import { MobileTelemetrySheet } from './components/MobileTelemetrySheet';
import { ProcessCards } from './components/ProcessCards';
import { ProcessTable, type SortDirection, type SortField } from './components/ProcessTable';
import { createBrowserMockSnapshot, tauriBridge } from './ipc/bridge';
import { decodeSystemSnapshot } from './ipc/decoder';
import type { ProcessActionCommand } from './ipc/types';
import { TelemetryStore, type TelemetryViewState } from './store/telemetryStore';

const MOBILE_BREAKPOINT_PX = 768;

export function App() {
  const [store] = useState(() => new TelemetryStore());
  const [view, setView] = useState<TelemetryViewState>(() => store.getViewState());
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [groupByContainer, setGroupByContainer] = useState(false);
  const [sortField, setSortField] = useState<SortField>('cpu');
  const [sortDirection, setSortDirection] = useState<SortDirection>('desc');
  const [searchQuery, setSearchQuery] = useState('');
  const [suspendedPids, setSuspendedPids] = useState<Set<number>>(() => new Set());
  const [killedPids, setKilledPids] = useState<Set<number>>(() => new Set());
  const [isMobile, setIsMobile] = useState(
    () => typeof window !== 'undefined' && window.innerWidth < MOBILE_BREAKPOINT_PX,
  );

  useEffect(() => {
    const onResize = () => setIsMobile(window.innerWidth < MOBILE_BREAKPOINT_PX);
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, []);

  useEffect(() => {
    if (!tauriBridge.isTauriRuntime()) {
      let tick = 0;
      const pushMock = () => {
        store.ingestSnapshot(createBrowserMockSnapshot(tick, suspendedPids, killedPids));
        setView(store.getViewState());
        tick += 1;
      };
      pushMock();
      const timer = window.setInterval(pushMock, 500);
      return () => window.clearInterval(timer);
    }

    let unsub: (() => void) | null = null;
    void (async () => {
      unsub = await tauriBridge.subscribeTelemetry((bytes) => {
        store.ingestSnapshot(decodeSystemSnapshot(bytes));
        setView(store.getViewState());
      });
      const [catalog, history] = await Promise.all([
        tauriBridge.getStaticCatalog(),
        tauriBridge.getHistory(),
      ]);
      store.seedStaticCatalog(catalog);
      store.seedHistory(history);
      setView(store.getViewState());
    })();
    return () => {
      unsub?.();
    };
  }, [store, suspendedPids, killedPids]);

  const filteredRows = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) {
      return view.rows;
    }
    return view.rows.filter(
      (row) =>
        row.name.toLowerCase().includes(q) ||
        String(row.pid).includes(q) ||
        (row.groupOrContainer?.toLowerCase().includes(q) ?? false),
    );
  }, [view.rows, searchQuery]);

  const selectedRow = useMemo(
    () => (selectedKey ? view.rows.find((r) => r.keyString === selectedKey) ?? null : null),
    [selectedKey, view.rows],
  );

  const handleSortChange = useCallback(
    (field: SortField) => {
      if (field === sortField) {
        setSortDirection((prev) => (prev === 'desc' ? 'asc' : 'desc'));
      } else {
        setSortField(field);
        setSortDirection('desc');
      }
    },
    [sortField],
  );

  const handleAction = useCallback(async (pid: number, action: ProcessActionCommand) => {
    if (tauriBridge.isTauriRuntime()) {
      await tauriBridge.dispatchProcessAction(pid, action);
      return;
    }
    if (action === 'suspend') {
      setSuspendedPids((prev) => new Set(prev).add(pid));
    } else if (action === 'resume') {
      setSuspendedPids((prev) => {
        const next = new Set(prev);
        next.delete(pid);
        return next;
      });
    } else if (action === 'kill' || action === 'terminate') {
      setKilledPids((prev) => new Set(prev).add(pid));
    }
  }, []);

  return (
    <div className="app-shell">
      <header className="topbar">
        <strong>sysmon</strong>
        <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <input
            aria-label="Filter processes"
            placeholder="Filter PID, name, group..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
          />
          <button type="button" onClick={() => setGroupByContainer((prev) => !prev)}>
            {groupByContainer ? 'Ungrouped' : 'Group by Container/Service'}
          </button>
        </div>
      </header>

      <main className="main-content" style={{ flex: 1, minHeight: 0, display: 'flex' }}>
        {isMobile ? (
          <ProcessCards
            rows={filteredRows}
            onAction={handleAction}
            onSelectCard={(row) => setSelectedKey(row.keyString)}
          />
        ) : (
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
        )}
      </main>

      {selectedRow &&
        (isMobile ? (
          <MobileTelemetrySheet
            row={selectedRow}
            hasPerPidNet={view.capabilities?.has_per_pid_network ?? false}
            onAction={handleAction}
            onClose={() => setSelectedKey(null)}
          />
        ) : (
          <InspectorDrawer
            row={selectedRow}
            hasPerPidNet={view.capabilities?.has_per_pid_network ?? false}
            onAction={handleAction}
            onClose={() => setSelectedKey(null)}
          />
        ))}
    </div>
  );
}

export default App;
