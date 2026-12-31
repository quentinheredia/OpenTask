import type { ProcessDetailsState } from '../hooks/useProcessDetails';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import { formatBytes, formatRate, isMeasured, stateLabel, WITHHELD_NOTE } from '../utils/format';
import { ProcessDetailsPanel } from './ProcessDetailsPanel';
import { SparklineCanvas } from './SparklineCanvas';

interface MobileTelemetrySheetProps {
  row: MergedProcessRow | null;
  hasPerPidNet: boolean;
  details: ProcessDetailsState;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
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
  const measured = isMeasured(row.stateChar);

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

        {measured ? (
          <SparklineCanvas
            samples={row.cpuHistory}
            width={320}
            height={64}
            label="Mobile process CPU sparkline"
          />
        ) : (
          <p className="muted">{WITHHELD_NOTE}</p>
        )}

        <div className="inspector-grid">
          <div className="inspector-kv">
            <span className="inspector-kv__label">RAM (RSS / Virtual)</span>
            <span className="num">
              {measured ? `${formatBytes(row.rssBytes)} / ${formatBytes(row.virtualBytes)}` : 'n/a'}
            </span>
          </div>
          <div className="inspector-kv">
            <span className="inspector-kv__label">Disk & Net I/O</span>
            <span className="num">
              Disk {measured ? formatRate(row.diskReadBps + row.diskWriteBps) : 'n/a'} · Net{' '}
              {hasPerPidNet ? formatRate(row.netRxBps + row.netTxBps) : 'n/a'}
            </span>
          </div>
        </div>

        <ProcessDetailsPanel state={details} />

        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
          <button
            type="button"
            className="btn btn--warn"
            onClick={() => onAction(row, isFrozen ? 'resume' : 'suspend')}
          >
            {isFrozen ? 'Thaw' : 'Freeze'}
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => onAction(row, 'terminate')}
          >
            Terminate
          </button>
          <button
            type="button"
            className="btn btn--crit"
            onClick={() => onAction(row, 'kill')}
          >
            Kill
          </button>
        </div>
      </div>
    </div>
  );
}

