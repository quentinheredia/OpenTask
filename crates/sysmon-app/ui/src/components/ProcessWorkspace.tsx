import { useMemo } from 'react';
import { useProcessDetails, type FetchProcessDetails } from '../hooks/useProcessDetails';
import { useSort } from '../hooks/useSort';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import type { TelemetryViewState } from '../store/telemetryStore';
import { InspectorDrawer } from './InspectorDrawer';
import { MobileTelemetrySheet } from './MobileTelemetrySheet';
import { ProcessCards } from './ProcessCards';
import { ProcessTable } from './ProcessTable';

interface ProcessWorkspaceProps {
  view: TelemetryViewState;
  searchQuery: string;
  isMobile: boolean;
  groupByContainer: boolean;
  selectedKey: string | null;
  onSelectKey: (key: string | null) => void;
  fetchDetails: FetchProcessDetails;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
}

/** The process list with the inspector of the selected one. */
export function ProcessWorkspace({
  view,
  searchQuery,
  isMobile,
  groupByContainer,
  selectedKey,
  onSelectKey,
  fetchDetails,
  onAction,
}: ProcessWorkspaceProps) {
  const sort = useSort('cpu');
  const rows = useMemo(() => filterRows(view.rows, searchQuery), [view.rows, searchQuery]);
  const selectedRow = useMemo(
    () => view.rows.find((row) => row.keyString === selectedKey) ?? null,
    [view.rows, selectedKey],
  );
  const inspector = {
    row: selectedRow,
    hasPerPidNet: view.capabilities?.has_per_pid_network ?? false,
    details: useProcessDetails(fetchDetails, selectedRow, !view.isScrubbing),
    onAction,
    onClose: () => onSelectKey(null),
  };
  const select = (row: MergedProcessRow) => onSelectKey(row.keyString);

  return (
    <main className="main-workspace">
      {isMobile ? (
        <>
          <ProcessCards rows={rows} onAction={onAction} onSelectCard={select} />
          <MobileTelemetrySheet {...inspector} />
        </>
      ) : (
        <>
          <ProcessTable
            rows={rows}
            capabilities={view.capabilities}
            selectedKey={selectedKey}
            groupByContainer={groupByContainer}
            sortField={sort.field}
            sortDirection={sort.direction}
            onSortChange={sort.change}
            onSelectRow={select}
          />
          <InspectorDrawer {...inspector} />
        </>
      )}
    </main>
  );
}

function filterRows(rows: MergedProcessRow[], searchQuery: string): MergedProcessRow[] {
  const needle = searchQuery.trim().toLowerCase();
  if (!needle) {
    return rows;
  }
  return rows.filter(
    (row) =>
      row.name.toLowerCase().includes(needle) ||
      String(row.pid).includes(needle) ||
      (row.groupOrContainer?.toLowerCase().includes(needle) ?? false),
  );
}
