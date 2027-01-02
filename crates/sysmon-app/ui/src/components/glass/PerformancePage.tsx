import { useMemo, useState } from 'react';
import type { FramePoint, TelemetryViewState } from '../../store/telemetryStore';
import { formatBytes } from '../../utils/format';
import { formatPercent, formatThroughput } from '../../utils/metrics';
import { ProcessTable } from '../ProcessTable';
import { useSort } from '../../hooks/useSort';
import { AreaChart } from './AreaChart';
import { metricChart } from './metricCharts';
import { Legend } from './OverviewPage';
import { ProcessActions } from './ProcessActions';
import type { PageProps } from './types';

const CORE_BARS = 14;

export function PerformancePage({ view, onAction, onInspect }: PageProps) {
  const sort = useSort('cpu');
  const [filter, setFilter] = useState<'all' | 'active'>('active');
  const rows = useMemo(
    () => (filter === 'all' ? view.rows : view.rows.filter((row) => row.cpuUsagePercent > 0)),
    [view.rows, filter],
  );
  const canSuspend = view.capabilities?.can_suspend_resume ?? false;

  return (
    <>
      <h1 className="page-title">Performance</h1>
      <div className="performance-grid">
        <CpuHero view={view} />
        <MemoryBreakdown view={view} />
        <DiskThroughput view={view} />
        <section className="panel pid-panel" aria-label="CPU processes">
          <div className="metric__head">
            <h2 className="panel__title">CPU: {filter === 'all' ? 'all PIDs' : 'all active PIDs'}</h2>
            <div className="segmented">
              {(['active', 'all'] as const).map((choice) => (
                <button
                  key={choice}
                  type="button"
                  aria-pressed={filter === choice}
                  onClick={() => setFilter(choice)}
                >
                  {choice === 'all' ? 'All' : 'Active'}
                </button>
              ))}
            </div>
          </div>
          <ProcessTable
            rows={rows}
            capabilities={view.capabilities}
            selectedKey={null}
            groupByContainer={false}
            sortField={sort.field}
            sortDirection={sort.direction}
            onSortChange={sort.change}
            onSelectRow={onInspect}
            renderActions={(row) => (
              <ProcessActions row={row} canSuspend={canSuspend} onAction={onAction} />
            )}
          />
        </section>
      </div>
    </>
  );
}

type ViewProps = { view: TelemetryViewState };

function CpuHero({ view }: ViewProps) {
  const chart = useMemo(() => metricChart(view, 'cpu'), [view]);
  const percent = view.current?.cpuPercent ?? null;
  const cores = view.current?.corePercents ?? [];
  const temperature = view.system?.temp_celsius ?? null;
  return (
    <section className="panel cpu-hero" aria-label="CPU utilization">
      <div className="cpu-hero__main">
        <h2 className="panel__title">CPU utilization</h2>
        <div className="metric__value num">{percent === null ? 'n/a' : formatPercent(percent)}</div>
        <p className="metric__note num">
          {percent === null
            ? 'Not measured'
            : `${cores.length} logical cores${temperature === null ? '' : ` · ${temperature.toFixed(1)} °C`}`}
        </p>
        <AreaChart label="CPU utilization" {...chart} format={formatPercent} framesBehind={view.framesBehind} annotated />
      </div>
      <div className="cpu-hero__cores">
        <h3 className="panel__title">Per-core utilization</h3>
        <div className="core-grid">
          {cores.map((value, core) => (
            <Core key={core} core={core} value={value} recent={recentFrames(view)} />
          ))}
        </div>
      </div>
    </section>
  );
}

/** The last few frames up to the one shown. */
function recentFrames({ points, framesBehind }: TelemetryViewState): readonly FramePoint[] {
  const end = Math.max(0, points.length - framesBehind);
  return points.slice(Math.max(0, end - CORE_BARS), end);
}

function Core({ core, value, recent }: { core: number; value: number; recent: readonly FramePoint[] }) {
  return (
    <div className="core">
      <span className="core__name">Core #{core}</span>
      <span className="core__value num">{formatPercent(value)}</span>
      <span className="core__bars" aria-hidden="true">
        {recent.map((point) => (
          <i key={point.seq} style={{ height: `${Math.max(4, point.corePercents[core] ?? 0)}%` }} />
        ))}
      </span>
    </div>
  );
}

function MemoryBreakdown({ view }: ViewProps) {
  const { system } = view;
  const total = system?.mem_total_bytes ?? 0;
  const used = system?.mem_used_bytes ?? 0;
  const available = system?.mem_available_bytes ?? 0;
  const percentOf = (part: number, whole: number) => (whole > 0 ? Math.min(100, (part / whole) * 100) : 0);
  const swapTotal = system?.swap_total_bytes ?? 0;
  const swapUsed = system?.swap_used_bytes ?? 0;
  return (
    <section className="panel" aria-label="Memory breakdown">
      <h2 className="panel__title">Memory breakdown</h2>
      <div className="metric__value num">
        {formatBytes(used)}{' '}
        <small>
          / {formatBytes(total)} ({formatPercent(percentOf(used, total))})
        </small>
      </div>
      <div className="usage-bar">
        <i style={{ width: `${percentOf(used, total)}%`, background: 'var(--cpu)' }} />
      </div>
      <div className="usage-bar usage-bar--thin">
        <i style={{ width: `${percentOf(swapUsed, swapTotal)}%`, background: 'var(--disk)' }} />
      </div>
      <dl className="usage-legend num">
        <UsageItem color="var(--cpu)" name="Used" value={formatBytes(used)} />
        <UsageItem color="var(--track)" name="Available" value={formatBytes(available)} />
        <UsageItem
          color="var(--disk)"
          name="Swap"
          value={swapTotal > 0 ? `${formatBytes(swapUsed)} / ${formatBytes(swapTotal)}` : 'None'}
        />
      </dl>
    </section>
  );
}

function UsageItem({ color, name, value }: { color: string; name: string; value: string }) {
  return (
    <div>
      <dt>
        <i className="swatch" style={{ background: color }} />
        {name}
      </dt>
      <dd>{value}</dd>
    </div>
  );
}

function DiskThroughput({ view }: ViewProps) {
  const chart = useMemo(() => metricChart(view, 'disk'), [view]);
  const read = view.current?.diskReadBps ?? 0;
  const write = view.current?.diskWriteBps ?? 0;
  return (
    <section className="panel disk" aria-label="Disk throughput">
      <div>
        <h2 className="panel__title">Disk throughput</h2>
        <div className="metric__value num">{formatThroughput(read + write)}</div>
        <p className="metric__note num">
          Read {formatThroughput(read)}
          <br />
          Write {formatThroughput(write)}
        </p>
        <Legend series={chart.series} />
      </div>
      <AreaChart label="Disk throughput" {...chart} format={formatThroughput} framesBehind={view.framesBehind} bare />
    </section>
  );
}
