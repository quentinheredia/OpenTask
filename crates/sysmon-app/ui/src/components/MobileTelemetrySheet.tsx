import type { ProcessDetailsState } from '../hooks/useProcessDetails';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import { formatBytes, formatRate, stateLabel } from '../utils/format';
import { ProcessDetailsPanel } from './ProcessDetailsPanel';
import { SparklineCanvas } from './SparklineCanvas';

interface MobileTelemetrySheetProps {
  row: MergedProcessRow | null;
  hasPerPidNet: boolean;
  details: ProcessDetailsState;
  onAction: (pid: number, action: ProcessActionCommand) => void;
  onClose: () => void;
}

export function MobileTelemetrySheet({
  row,
  hasPerPidNet,
  details,
  onAction,
  onClose,
}: MobileTelemetrySheetProps) {
  if (!row) {
    return null;
  }

  const isFrozen = row.stateChar === 'T';

  return (
    <div
      className="sheet-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Process Telemetry Sheet"
      onClick={onClose}
    >
      <div className="bottom-sheet" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <div>
            <strong style={{ fontSize: '15px' }}>{row.name}</strong>
            <div className="muted num" style={{ fontSize: '11px' }}>
              PID {row.pid} · {stateLabel(row.stateChar)} · {row.groupOrContainer ?? 'ungrouped'}
            </div>
          </div>
          <button type="button" className="btn" onClick={onClose}>
            Done
          </button>
        </div>

        <SparklineCanvas
          samples={row.cpuHistory}
          width={320}
          height={64}
          label="Mobile process CPU sparkline"
        />

        <div className="inspector-grid">
          <div className="inspector-kv">
            <span className="inspector-kv__label">RAM (RSS / Virtual)</span>
            <span className="num">
              {formatBytes(row.rssBytes)} / {formatBytes(row.virtualBytes)}
            </span>
          </div>
          <div className="inspector-kv">
            <span className="inspector-kv__label">Disk & Net I/O</span>
            <span className="num">
              Disk {formatRate(row.diskReadBps + row.diskWriteBps)} · Net{' '}
              {hasPerPidNet ? formatRate(row.netRxBps + row.netTxBps) : 'n/a'}
            </span>
          </div>
        </div>

        <ProcessDetailsPanel state={details} />

        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
          <button
            type="button"
            className="btn btn--warn"
            onClick={() => onAction(row.pid, isFrozen ? 'resume' : 'suspend')}
          >
            {isFrozen ? 'Thaw' : 'Freeze'}
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => onAction(row.pid, 'terminate')}
          >
            Terminate
          </button>
          <button
            type="button"
            className="btn btn--crit"
            onClick={() => onAction(row.pid, 'kill')}
          >
            Kill
          </button>
        </div>
      </div>
    </div>
  );
}

