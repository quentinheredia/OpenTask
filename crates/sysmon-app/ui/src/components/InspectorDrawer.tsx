import type { ProcessDetailsState } from '../hooks/useProcessDetails';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import { formatBytes, formatRate, isMeasured, stateLabel, WITHHELD_NOTE } from '../utils/format';
import { ProcessDetailsPanel } from './ProcessDetailsPanel';
import { SparklineCanvas } from './SparklineCanvas';

interface InspectorDrawerProps {
  row: MergedProcessRow | null;
  hasPerPidNet: boolean;
  details: ProcessDetailsState;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
  onClose: () => void;
}

export function InspectorDrawer({
  row,
  hasPerPidNet,
  details,
  onAction,
  onClose,
}: InspectorDrawerProps) {
  if (!row) {
    return null;
  }

  const isFrozen = row.stateChar === 'T';
  const measured = isMeasured(row.stateChar);

  return (
    <aside className="inspector-drawer" aria-label="Process Inspector Drawer">
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: '12px',
          flexWrap: 'wrap',
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
          <strong style={{ fontSize: '14px' }}>{row.name}</strong>
          <span className="badge num">PID {row.pid}</span>
          <span className={`state-pill state-pill--${row.stateChar}`}>
            {stateLabel(row.stateChar)}
          </span>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
          <button
            type="button"
            className="btn btn--warn"
            onClick={() => onAction(row, isFrozen ? 'resume' : 'suspend')}
          >
            {isFrozen ? 'Thaw (Resume)' : 'Freeze (Suspend)'}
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
            Force Kill
          </button>
          <button type="button" className="btn" onClick={onClose}>
            Close
          </button>
        </div>
      </div>

      <div className="inspector-grid">
        <div className="inspector-kv">
          <span className="inspector-kv__label">CPU History</span>
          {measured ? (
            <SparklineCanvas samples={row.cpuHistory} width={220} height={38} label="Process CPU sparkline" />
          ) : (
            <span className="muted">{WITHHELD_NOTE}</span>
          )}
        </div>
        <div className="inspector-kv">
          <span className="inspector-kv__label">User / Group</span>
          <span>
            {row.user} · {row.groupOrContainer ?? 'ungrouped'}
          </span>
        </div>
        <div className="inspector-kv">
          <span className="inspector-kv__label">Memory (RSS / Virtual)</span>
          <span className="num">
            {measured ? `${formatBytes(row.rssBytes)} / ${formatBytes(row.virtualBytes)}` : 'n/a'}
          </span>
        </div>
        <div className="inspector-kv">
          <span className="inspector-kv__label">Disk & Network</span>
          <span className="num">
            Disk{' '}
            {measured
              ? `R ${formatRate(row.diskReadBps)} · W ${formatRate(row.diskWriteBps)}`
              : 'n/a'}{' '}
            · Net{' '}
            {hasPerPidNet ? formatRate(row.netRxBps + row.netTxBps) : 'n/a'}
          </span>
        </div>
        <div className="inspector-kv">
          <span className="inspector-kv__label">Executable / Command</span>
          <span className="muted inspector-command">
            {row.cmdline || row.exePath || 'n/a'}
          </span>
        </div>
      </div>

      <ProcessDetailsPanel state={details} />
    </aside>
  );
}

