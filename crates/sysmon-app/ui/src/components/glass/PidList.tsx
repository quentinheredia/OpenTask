import { useMemo } from 'react';
import type { MergedProcessRow, ProcessActionCommand } from '../../ipc/types';
import { METRICS, topConsumers, type MetricId } from '../../utils/metrics';
import { ProcessActions } from './ProcessActions';

interface PidListProps {
  metric: MetricId;
  rows: readonly MergedProcessRow[];
  limit: number;
  canSuspend: boolean;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
  onSelect: (row: MergedProcessRow) => void;
}

/** The heaviest processes for one metric. */
export function PidList({ metric, rows, limit, canSuspend, onAction, onSelect }: PidListProps) {
  const { label, valueOf, format, color } = METRICS[metric];
  const top = useMemo(() => topConsumers(rows, metric, limit), [rows, metric, limit]);
  const highest = top[0] ? valueOf(top[0]) : 1;

  if (top.length === 0) {
    return <p className="empty-note">No process is using any right now.</p>;
  }
  return (
    <ul className="pid-list" aria-label={`Top processes by ${label}`}>
      {top.map((row) => (
        <li key={row.keyString} className="pid-row">
          <span
            className="pid-row__share"
            style={{ width: `${(valueOf(row) / highest) * 100}%`, background: color }}
          />
          <span className="pid-row__pid num">{row.pid}</span>
          <button type="button" className="pid-row__name" title={row.cmdline || row.name} onClick={() => onSelect(row)}>
            {row.name}
          </button>
          <span className="pid-row__value num">{format(valueOf(row))}</span>
          <ProcessActions row={row} canSuspend={canSuspend} onAction={onAction} />
        </li>
      ))}
    </ul>
  );
}
