import { useEffect, useMemo, useState } from 'react';
import { useProcessDetails, type FetchProcessDetails } from '../../hooks/useProcessDetails';
import { formatThroughput, topConsumers } from '../../utils/metrics';
import { networkAccessHint } from '../../utils/privilege';
import { Sockets, statusNote } from '../ProcessDetailsPanel';
import { AreaChart } from './AreaChart';
import { Icon } from './icons';
import { metricChart } from './metricCharts';
import { Legend } from './OverviewPage';
import { PidList } from './PidList';
import { readingOf } from './readings';
import type { PageProps } from './types';

const LISTED_PIDS = 12;

export function NetworkPage({
  view,
  onAction,
  onInspect,
  fetchDetails,
}: PageProps & { fetchDetails: FetchProcessDetails }) {
  const isMeasured = view.capabilities?.has_per_pid_network ?? false;
  const reading = readingOf(view, 'net');
  const chart = useMemo(() => metricChart(view, 'net'), [view]);
  const top = useMemo(() => topConsumers(view.rows, 'net', 1)[0], [view.rows]);

  // The busiest process can change with every frame. Its sockets stay on
  // screen until another is picked, or it exits.
  const [focusKey, setFocusKey] = useState<string | null>(null);
  const focused = view.rows.find((row) => row.keyString === focusKey) ?? null;
  const topKey = top?.keyString ?? null;
  useEffect(() => {
    if (focused === null && topKey !== null) {
      setFocusKey(topKey);
    }
  }, [focused, topKey]);
  const details = useProcessDetails(fetchDetails, focused, !view.isScrubbing);

  return (
    <>
      <h1 className="page-title">Network</h1>
      <div className="network-grid">
        <section className="panel bandwidth" aria-label="Bandwidth">
          <div className="metric__head">
            <h2 className="panel__title">Bandwidth, last 60 seconds</h2>
            <span className={`status-chip ${isMeasured ? 'status-chip--on' : ''}`}>
              {isMeasured ? 'Network probe active' : 'Network probe off'}
            </span>
          </div>
          <div className="metric__value num">{reading.value ?? 'n/a'}</div>
          <p className="metric__note num">
            {isMeasured ? reading.note : networkAccessHint()}
          </p>
          <AreaChart label="Network bandwidth" {...chart} format={formatThroughput} framesBehind={view.framesBehind} />
          {isMeasured ? <Legend series={chart.series} /> : null}
        </section>

        {top ? (
          <section className="panel top-net" aria-label="Top network consumer">
            <h2 className="panel__title">Top network consumer</h2>
            <button type="button" className="top-net__name" onClick={() => onInspect(top)}>
              {top.name} <span className="num">· PID {top.pid}</span>
            </button>
            <p className="metric__note num">
              In {formatThroughput(top.netRxBps)} · Out {formatThroughput(top.netTxBps)}
            </p>
            {top.keyString !== focusKey ? (
              <button type="button" className="glass-btn glass-btn--small" onClick={() => setFocusKey(top.keyString)}>
                <Icon name="network" size={12} /> Show its sockets
              </button>
            ) : null}
          </section>
        ) : null}

        {focused ? (
          <section className="panel sockets" aria-label="Active sockets">
            <h2 className="panel__title">
              Active sockets: {focused.name} <span className="muted num">PID {focused.pid}</span>
            </h2>
            {details.status === 'ready' ? (
              <Sockets sockets={details.details.sockets} />
            ) : (
              <p className="empty-note">{statusNote(details)}</p>
            )}
          </section>
        ) : null}

        {isMeasured ? (
          <section className="panel net-pids" aria-label="Rates per process">
            <h2 className="panel__title">Rates per process</h2>
            <PidList
              metric="net"
              rows={view.rows}
              limit={LISTED_PIDS}
              canSuspend={view.capabilities?.can_suspend_resume ?? false}
              onAction={onAction}
              onSelect={(row) => setFocusKey(row.keyString)}
            />
          </section>
        ) : null}
      </div>
    </>
  );
}
