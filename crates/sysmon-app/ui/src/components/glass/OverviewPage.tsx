import { useMemo, useState, type CSSProperties } from 'react';
import { METRICS, topConsumers, type MetricId } from '../../utils/metrics';
import { AreaChart } from './AreaChart';
import { metricChart } from './metricCharts';
import { PidList } from './PidList';
import { cpuTrend, readingOf } from './readings';
import type { PageProps } from './types';

const CARDS: readonly MetricId[] = ['cpu', 'mem', 'disk', 'net'];
const EXPANDED_PIDS = 8;

export function OverviewPage(props: PageProps) {
  return (
    <>
      <h1 className="page-title">Overview</h1>
      <div className="overview-grid">
        {CARDS.map((metric) => (
          <MetricCard key={metric} metric={metric} {...props} />
        ))}
      </div>
    </>
  );
}

function MetricCard({ metric, view, onAction, onInspect }: PageProps & { metric: MetricId }) {
  const [isExpanded, setIsExpanded] = useState(false);
  const { label, color, valueOf, format } = METRICS[metric];
  const reading = readingOf(view, metric);
  const chart = useMemo(() => metricChart(view, metric), [view, metric]);
  const top = useMemo(() => topConsumers(view.rows, metric, 1)[0], [view.rows, metric]);
  const isRate = metric === 'disk' || metric === 'net';

  return (
    <section className="panel metric" aria-label={label} style={{ '--tone': color } as CSSProperties}>
      <div className="metric__head">
        <h2 className="panel__title">{label}</h2>
        {isRate && reading.value !== null ? <Legend series={chart.series} /> : null}
      </div>
      <div className="metric__value num" data-testid={`system-${metric}`}>
        {reading.value ?? 'n/a'}
      </div>
      <p className="metric__note num">
        {reading.note}
        {metric === 'cpu' ? <Trend view={view} /> : null}
      </p>
      <AreaChart label={label} {...chart} format={isRate ? format : (v) => `${v.toFixed(0)}%`} framesBehind={view.framesBehind} />
      <div className="metric__foot">
        {top ? (
          <button type="button" className="top-chip num" onClick={() => onInspect(top)}>
            Top: {top.name} (PID {top.pid}) · {format(valueOf(top))}
          </button>
        ) : (
          <span className="top-chip top-chip--none">No top process</span>
        )}
        <button
          type="button"
          className="glass-btn glass-btn--small"
          aria-expanded={isExpanded}
          onClick={() => setIsExpanded(!isExpanded)}
        >
          {isExpanded ? 'Collapse PIDs ▴' : 'Expand PIDs ▾'}
        </button>
      </div>
      {isExpanded ? (
        <PidList
          metric={metric}
          rows={view.rows}
          limit={EXPANDED_PIDS}
          canSuspend={view.capabilities?.can_suspend_resume ?? false}
          onAction={onAction}
          onSelect={onInspect}
        />
      ) : null}
    </section>
  );
}

function Trend({ view }: Pick<PageProps, 'view'>) {
  const trend = cpuTrend(view);
  if (trend === null) {
    return null;
  }
  const rose = trend.points > 0;
  return (
    <>
      <span className={rose ? 'trend--up' : 'trend--down'}>
        {rose ? '+' : ''}
        {trend.points.toFixed(1)} pts
      </span>{' '}
      over {trend.seconds}s
    </>
  );
}

export function Legend({ series }: { series: readonly { label: string; color: string }[] }) {
  return (
    <span className="legend">
      {series.map(({ label, color }) => (
        <span key={label}>
          <i className="swatch" style={{ background: color }} />
          {label}
        </span>
      ))}
    </span>
  );
}
