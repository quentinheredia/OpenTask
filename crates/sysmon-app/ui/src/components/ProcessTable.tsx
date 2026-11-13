import { useMemo, useState, type UIEvent } from 'react';
import type { MergedProcessRow, TelemetryCapabilities } from '../ipc/types';
import { cpuSeverityClass, formatBytes, formatRate, stateLabel } from '../utils/format';

export type SortField = 'pid' | 'name' | 'cpu' | 'ram' | 'disk' | 'net';
export type SortDirection = 'asc' | 'desc';

interface ProcessTableProps {
  rows: readonly MergedProcessRow[];
  capabilities: TelemetryCapabilities | null;
  selectedKey: string | null;
  groupByContainer: boolean;
  sortField: SortField;
  sortDirection: SortDirection;
  onSortChange: (field: SortField) => void;
  onSelectRow: (row: MergedProcessRow) => void;
}

type VirtualItem =
  | { kind: 'group'; groupName: string; count: number; totalCpu: number; totalRam: number }
  | { kind: 'process'; row: MergedProcessRow };

const ROW_HEIGHT_PX = 32;
const DEFAULT_VIEWPORT_HEIGHT_PX = 640;
const OVERSCAN_ROWS = 6;

function compareRows(a: MergedProcessRow, b: MergedProcessRow, field: SortField): number {
  switch (field) {
    case 'pid':
      return a.pid - b.pid;
    case 'name':
      return a.name.localeCompare(b.name);
    case 'cpu':
      return a.cpuUsagePercent - b.cpuUsagePercent;
    case 'ram':
      return a.rssBytes - b.rssBytes;
    case 'disk':
      return a.diskReadBps + a.diskWriteBps - (b.diskReadBps + b.diskWriteBps);
    case 'net':
      return a.netRxBps + a.netTxBps - (b.netRxBps + b.netTxBps);
  }
}

export function ProcessTable({
  rows,
  capabilities,
  selectedKey,
  groupByContainer,
  sortField,
  sortDirection,
  onSortChange,
  onSelectRow,
}: ProcessTableProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(DEFAULT_VIEWPORT_HEIGHT_PX);
  const [collapsedGroups, setCollapsedGroups] = useState<ReadonlySet<string>>(() => new Set());

  const sortedRows = useMemo(() => {
    const copy = rows.slice();
    const factor = sortDirection === 'asc' ? 1 : -1;
    copy.sort((a, b) => {
      const diff = compareRows(a, b, sortField);
      if (diff !== 0) {
        return diff * factor;
      }
      return a.pid - b.pid;
    });
    return copy;
  }, [rows, sortField, sortDirection]);

  const virtualItems = useMemo<VirtualItem[]>(() => {
    if (!groupByContainer) {
      return sortedRows.map((row) => ({ kind: 'process', row }));
    }

    const groups = new Map<string, MergedProcessRow[]>();
    for (let i = 0; i < sortedRows.length; i += 1) {
      const row = sortedRows[i];
      const groupName = row.groupOrContainer ?? 'ungrouped';
      const bucket = groups.get(groupName);
      if (bucket) {
        bucket.push(row);
      } else {
        groups.set(groupName, [row]);
      }
    }

    const items: VirtualItem[] = [];
    for (const [groupName, members] of groups.entries()) {
      let totalCpu = 0;
      let totalRam = 0;
      for (let i = 0; i < members.length; i += 1) {
        totalCpu += members[i].cpuUsagePercent;
        totalRam += members[i].rssBytes;
      }
      items.push({
        kind: 'group',
        groupName,
        count: members.length,
        totalCpu,
        totalRam,
      });
      if (!collapsedGroups.has(groupName)) {
        for (let i = 0; i < members.length; i += 1) {
          items.push({ kind: 'process', row: members[i] });
        }
      }
    }
    return items;
  }, [sortedRows, groupByContainer, collapsedGroups]);

  const effectiveHeight = viewportHeight > 0 ? viewportHeight : DEFAULT_VIEWPORT_HEIGHT_PX;
  const startIndex = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT_PX) - OVERSCAN_ROWS);
  const visibleCount = Math.ceil(effectiveHeight / ROW_HEIGHT_PX) + OVERSCAN_ROWS * 2;
  const endIndex = Math.min(virtualItems.length, startIndex + visibleCount);
  const visibleSlice = virtualItems.slice(startIndex, endIndex);
  const totalHeight = virtualItems.length * ROW_HEIGHT_PX;
  const hasPerPidNet = capabilities?.has_per_pid_network ?? false;

  const handleScroll = (e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    setScrollTop(el.scrollTop);
    if (el.clientHeight > 0 && el.clientHeight !== viewportHeight) {
      setViewportHeight(el.clientHeight);
    }
  };

  const toggleGroup = (groupName: string) => {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      if (next.has(groupName)) {
        next.delete(groupName);
      } else {
        next.add(groupName);
      }
      return next;
    });
  };

  const sortArrow = (field: SortField) => {
    if (sortField !== field) {
      return '';
    }
    return sortDirection === 'desc' ? ' ▼' : ' ▲';
  };

  return (
    <div className="table-surface" role="table" aria-label="Process Telemetry Table">
      <div className="table-header" role="rowgroup">
        <button
          type="button"
          className="table-header__btn"
          onClick={() => onSortChange('pid')}
        >
          PID{sortArrow('pid')}
        </button>
        <button
          type="button"
          className="table-header__btn"
          onClick={() => onSortChange('name')}
        >
          Name{sortArrow('name')}
        </button>
        <span>Group / Container</span>
        <button
          type="button"
          className="table-header__btn table-header__btn--right"
          onClick={() => onSortChange('cpu')}
        >
          CPU%{sortArrow('cpu')}
        </button>
        <button
          type="button"
          className="table-header__btn table-header__btn--right"
          onClick={() => onSortChange('ram')}
        >
          RAM{sortArrow('ram')}
        </button>
        <button
          type="button"
          className="table-header__btn table-header__btn--right"
          onClick={() => onSortChange('disk')}
        >
          Disk I/O{sortArrow('disk')}
        </button>
        <button
          type="button"
          className="table-header__btn table-header__btn--right"
          onClick={() => onSortChange('net')}
        >
          Net I/O{sortArrow('net')}
        </button>
        <span className="cell-right">State</span>
      </div>

      <div className="table-scroll" onScroll={handleScroll}>
        <div style={{ height: `${totalHeight}px`, position: 'relative' }}>
          {visibleSlice.map((item, offset) => {
            const absoluteIndex = startIndex + offset;
            const top = absoluteIndex * ROW_HEIGHT_PX;

            if (item.kind === 'group') {
              const collapsed = collapsedGroups.has(item.groupName);
              return (
                <div
                  key={`group:${item.groupName}`}
                  role="row"
                  className="table-group-row"
                  style={{ top: `${top}px` }}
                  onClick={() => toggleGroup(item.groupName)}
                >
                  <span>
                    {collapsed ? '▸' : '▾'} {item.groupName} ({item.count})
                  </span>
                  <span className="num muted">
                    {item.totalCpu.toFixed(1)}% CPU · {formatBytes(item.totalRam)}
                  </span>
                </div>
              );
            }

            const { row } = item;
            const sev = cpuSeverityClass(row.cpuUsagePercent);
            const cpuClass =
              sev === 'crit' ? 'cpu-crit' : sev === 'warn' ? 'cpu-warn' : '';
            const isSelected = selectedKey === row.keyString;

            return (
              <div
                key={row.keyString}
                role="row"
                data-testid="process-row"
                className={`table-row ${isSelected ? 'table-row--selected' : ''}`}
                style={{ top: `${top}px` }}
                onClick={() => onSelectRow(row)}
              >
                <span className="num muted">{row.pid}</span>
                <span className="cell-ellipsis" title={row.cmdline || row.name}>
                  {row.name}
                </span>
                <span className="cell-ellipsis muted">{row.groupOrContainer ?? '—'}</span>
                <span className={`cell-right num ${cpuClass}`}>
                  {row.cpuUsagePercent.toFixed(1)}%
                </span>
                <span className="cell-right num">{formatBytes(row.rssBytes)}</span>
                <span className="cell-right num muted">
                  {formatRate(row.diskReadBps + row.diskWriteBps)}
                </span>
                <span className="cell-right num muted">
                  {hasPerPidNet ? formatRate(row.netRxBps + row.netTxBps) : 'n/a'}
                </span>
                <span className="cell-right">
                  <span className={`state-pill state-pill--${row.stateChar}`}>
                    {stateLabel(row.stateChar)}
                  </span>
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

