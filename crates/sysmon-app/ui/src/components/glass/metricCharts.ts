import type { TelemetryViewState } from '../../store/telemetryStore';
import { METRICS, rateScale, type MetricId } from '../../utils/metrics';
import type { ChartSeries } from './AreaChart';

const PERCENT_MAX = 100;

interface MetricChart {
  series: ChartSeries[];
  max: number;
}

/** What to draw for a metric. */
export function metricChart(view: TelemetryViewState, metric: MetricId): MetricChart {
  const { color } = METRICS[metric];
  switch (metric) {
    case 'cpu':
      return { series: [{ label: 'CPU', color, values: view.cpuHistory }], max: PERCENT_MAX };
    case 'mem':
      return { series: [{ label: 'Memory', color, values: view.memHistory }], max: PERCENT_MAX };
    case 'disk':
      return rates([
        { label: 'Read', color, values: view.points.map((p) => p.diskReadBps) },
        { label: 'Write', color: 'var(--disk-2)', values: view.points.map((p) => p.diskWriteBps), dashed: true },
      ]);
    case 'net':
      return rates([
        { label: 'In', color, values: view.points.flatMap((p) => p.netRxBps ?? []) },
        { label: 'Out', color: 'var(--net-2)', values: view.points.flatMap((p) => p.netTxBps ?? []), dashed: true },
      ]);
  }
}

function rates(series: ChartSeries[]): MetricChart {
  return { series, max: rateScale(series.flatMap(({ values }) => values)) };
}
