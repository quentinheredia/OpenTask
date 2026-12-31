import { useRef, useState, type PointerEvent, type UIEvent } from 'react';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import { cpuSeverityClass, formatBytes, isMeasured, stateLabel } from '../utils/format';

interface ProcessCardsProps {
  rows: readonly MergedProcessRow[];
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
  onSelectCard: (row: MergedProcessRow) => void;
}

const CARD_HEIGHT_PX = 84;
const DEFAULT_VIEWPORT_HEIGHT_PX = 640;
const OVERSCAN_CARDS = 4;
const SWIPE_THRESHOLD_PX = 80;
const TAP_TOLERANCE_PX = 10;

export function ProcessCards({ rows, onAction, onSelectCard }: ProcessCardsProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(DEFAULT_VIEWPORT_HEIGHT_PX);
  const [dragState, setDragState] = useState<{ key: string; deltaX: number } | null>(null);
  const [confirmKillKey, setConfirmKillKey] = useState<string | null>(null);
  const activeGestureRef = useRef<{ key: string; startX: number; deltaX: number } | null>(null);

  const effectiveHeight = viewportHeight > 0 ? viewportHeight : DEFAULT_VIEWPORT_HEIGHT_PX;
  const startIndex = Math.max(0, Math.floor(scrollTop / CARD_HEIGHT_PX) - OVERSCAN_CARDS);
  const visibleCount = Math.ceil(effectiveHeight / CARD_HEIGHT_PX) + OVERSCAN_CARDS * 2;
  const endIndex = Math.min(rows.length, startIndex + visibleCount);
  const visibleSlice = rows.slice(startIndex, endIndex);
  const totalHeight = rows.length * CARD_HEIGHT_PX;

  const handleScroll = (e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    setScrollTop(el.scrollTop);
    if (el.clientHeight > 0 && el.clientHeight !== viewportHeight) {
      setViewportHeight(el.clientHeight);
    }
  };

  const handlePointerDown = (row: MergedProcessRow, e: PointerEvent<HTMLDivElement>) => {
    activeGestureRef.current = {
      key: row.keyString,
      startX: e.clientX,
      deltaX: 0,
    };
    setDragState({ key: row.keyString, deltaX: 0 });
    if (typeof e.currentTarget.setPointerCapture === 'function') {
      try {
        e.currentTarget.setPointerCapture(e.pointerId);
      } catch {
        // Ignore in synthetic test environments.
      }
    }
  };

  const handlePointerMove = (row: MergedProcessRow, e: PointerEvent<HTMLDivElement>) => {
    const gesture = activeGestureRef.current;
    if (!gesture || gesture.key !== row.keyString) {
      return;
    }
    const deltaX = e.clientX - gesture.startX;
    gesture.deltaX = deltaX;
    setDragState({ key: row.keyString, deltaX });
  };

  const handlePointerEnd = (row: MergedProcessRow, e: PointerEvent<HTMLDivElement>) => {
    const gesture = activeGestureRef.current;
    if (!gesture || gesture.key !== row.keyString) {
      return;
    }
    const finalDeltaX = e.clientX !== 0 || gesture.deltaX === 0 ? e.clientX - gesture.startX : gesture.deltaX;
    activeGestureRef.current = null;
    setDragState(null);

    if (finalDeltaX <= -SWIPE_THRESHOLD_PX) {
      setConfirmKillKey(null);
      onAction(row, row.stateChar === 'T' ? 'resume' : 'suspend');
      return;
    }

    if (finalDeltaX >= SWIPE_THRESHOLD_PX) {
      setConfirmKillKey(row.keyString);
      return;
    }

    if (Math.abs(finalDeltaX) < TAP_TOLERANCE_PX) {
      onSelectCard(row);
    }
  };

  return (
    <div
      className="cards-surface"
      role="list"
      aria-label="Process Cards"
      onScroll={handleScroll}
    >
      <div style={{ height: `${totalHeight}px`, position: 'relative' }}>
        {visibleSlice.map((row, offset) => {
          const index = startIndex + offset;
          const top = index * CARD_HEIGHT_PX;
          const activeDelta = dragState && dragState.key === row.keyString ? dragState.deltaX : 0;
          const sev = cpuSeverityClass(row.cpuUsagePercent);
          const cpuClass =
            sev === 'crit' ? 'cpu-crit' : sev === 'warn' ? 'cpu-warn' : '';
          const measured = isMeasured(row.stateChar);
          const awaitingKill = confirmKillKey === row.keyString;

          return (
            <div
              key={row.keyString}
              role="listitem"
              data-testid="process-card-wrap"
              className="process-card-wrap"
              style={{ top: `${top}px` }}
            >
              <div
                data-testid={`process-card-${row.pid}`}
                className="process-card"
                style={{
                  transform: `translateX(${activeDelta}px)`,
                  borderColor:
                    activeDelta <= -SWIPE_THRESHOLD_PX
                      ? 'var(--warn)'
                      : activeDelta >= SWIPE_THRESHOLD_PX
                        ? 'var(--crit)'
                        : undefined,
                }}
                onPointerDown={(e) => handlePointerDown(row, e)}
                onPointerMove={(e) => handlePointerMove(row, e)}
                onPointerUp={(e) => handlePointerEnd(row, e)}
                onPointerCancel={() => {
                  activeGestureRef.current = null;
                  setDragState(null);
                }}
              >
                <div className="process-card__top">
                  <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
                    <strong className="cell-ellipsis" style={{ fontSize: '13px' }}>
                      {row.name}
                    </strong>
                    {row.groupOrContainer ? (
                      <span className="badge" style={{ fontSize: '10px' }}>
                        {row.groupOrContainer}
                      </span>
                    ) : null}
                  </div>
                  <span className={`num ${cpuClass}`} style={{ fontSize: '13px', fontWeight: 700 }}>
                    {measured ? `${row.cpuUsagePercent.toFixed(1)}%` : 'n/a'}
                  </span>
                </div>

                <div className="process-card__bottom">
                  <span className="num">
                    PID {row.pid} · {measured ? formatBytes(row.rssBytes) : 'n/a'}
                  </span>
                  {awaitingKill ? (
                    <span style={{ display: 'inline-flex', gap: '6px' }}>
                      <button
                        type="button"
                        className="btn btn--crit"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmKillKey(null);
                          onAction(row, 'kill');
                        }}
                      >
                        Confirm Kill
                      </button>
                      <button
                        type="button"
                        className="btn"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmKillKey(null);
                        }}
                      >
                        Cancel
                      </button>
                    </span>
                  ) : (
                    <span className={`state-pill state-pill--${row.stateChar}`}>
                      {stateLabel(row.stateChar)}
                    </span>
                  )}
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

