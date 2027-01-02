import type { MergedProcessRow } from '../ipc/types';
import { formatBytes, formatRate, isMeasured } from './format';

export type MetricId = 'cpu' | 'mem' | 'disk' | 'net';

interface Metric {
  label: string;
  color: string;
  valueOf: (row: MergedProcessRow) => number;
  format: (value: number) => string;
}

export function formatThroughput(bytesPerSec: number): string {
  return formatRate(Math.round(bytesPerSec)).replace(/([KMG])\/s$/, '$1iB/s');
}

export const formatPercent = (value: number) => `${value.toFixed(1)}%`;

export const METRICS: Record<MetricId, Metric> = {
  cpu: {
    label: 'CPU',
    color: 'var(--cpu)',
    valueOf: (row) => row.cpuUsagePercent,
    format: formatPercent,
  },
  mem: {
    label: 'Memory',
    color: 'var(--mem)',
    valueOf: (row) => row.rssBytes,
    format: formatBytes,
  },
  disk: {
    label: 'Disk I/O',
    color: 'var(--disk)',
    valueOf: (row) => row.diskReadBps + row.diskWriteBps,
    format: formatThroughput,
  },
  net: {
    label: 'Network',
    color: 'var(--net)',
    valueOf: (row) => row.netRxBps + row.netTxBps,
    format: formatThroughput,
  },
};

/** The processes using most of a metric. Idle ones and those without a reading are left out. */
export function topConsumers(
  rows: readonly MergedProcessRow[],
  metric: MetricId,
  limit: number,
): MergedProcessRow[] {
  const { valueOf } = METRICS[metric];
  return rows
    .filter((row) => (metric === 'net' || isMeasured(row.stateChar)) && valueOf(row) > 0)
    .sort((a, b) => valueOf(b) - valueOf(a) || a.pid - b.pid)
    .slice(0, limit);
}

const KIB = 1024;
const SCALE_STEPS = [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024];

/** A round top for a chart of byte rates, so the scale does not move with every frame. */
export function rateScale(values: readonly number[]): number {
  const highest = Math.max(KIB, ...values);
  let unit = KIB;
  while (highest > unit * KIB) {
    unit *= KIB;
  }
  return unit * (SCALE_STEPS.find((step) => step * unit >= highest) ?? KIB);
}
