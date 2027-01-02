import { useEffect, useState, type MouseEvent } from 'react';
import type { MergedProcessRow, ProcessActionCommand } from '../../ipc/types';
import { Icon } from './icons';

const CONFIRM_MS = 3000;

interface ProcessActionsProps {
  row: MergedProcessRow;
  canSuspend: boolean;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
}

/**
 * Freeze, thaw and kill within a list. The list reorders itself as readings
 * change, so a kill takes two clicks on the same process.
 */
export function ProcessActions({ row, canSuspend, onAction }: ProcessActionsProps) {
  const [isArmed, setIsArmed] = useState(false);
  const isFrozen = row.stateChar === 'T';
  const target = `${row.name} (PID ${row.pid})`;

  useEffect(() => {
    if (!isArmed) {
      return;
    }
    const timer = window.setTimeout(() => setIsArmed(false), CONFIRM_MS);
    return () => window.clearTimeout(timer);
  }, [isArmed]);

  const act = (action: ProcessActionCommand) => (e: MouseEvent) => {
    e.stopPropagation();
    onAction(row, action);
  };

  return (
    <span className="row-actions" onClick={(e) => e.stopPropagation()}>
      <button
        type="button"
        className="row-btn row-btn--freeze"
        disabled={!canSuspend || isFrozen}
        aria-label={`Freeze ${target}`}
        onClick={act('suspend')}
      >
        <Icon name="freeze" size={11} />
        {isFrozen ? 'Frozen' : 'Freeze'}
      </button>
      <button
        type="button"
        className="row-btn row-btn--thaw"
        disabled={!canSuspend || !isFrozen}
        aria-label={`Thaw ${target}`}
        onClick={act('resume')}
      >
        <Icon name="thaw" size={11} />
        Thaw
      </button>
      <button
        type="button"
        className={`row-btn row-btn--kill ${isArmed ? 'row-btn--armed' : ''}`}
        aria-label={isArmed ? `Confirm killing ${target}` : `Kill ${target}`}
        onClick={(e) => {
          setIsArmed(!isArmed);
          if (isArmed) {
            act('kill')(e);
          }
        }}
      >
        <Icon name="kill" size={11} />
        {isArmed ? 'Sure?' : 'Kill'}
      </button>
    </span>
  );
}
