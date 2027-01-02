import type { TelemetryViewState } from '../../store/telemetryStore';
import { networkAccessHint } from '../../utils/privilege';
import { formatPercent, formatThroughput, type MetricId } from '../../utils/metrics';

export interface Reading {
  /** `null` when nothing measures it. */
  value: string | null;
  note: string;
}

/** The headline and the line under it for the frame shown. */
export function readingOf(view: TelemetryViewState, metric: MetricId): Reading {
  const { current, system } = view;
  if (current === null || system === null) {
    return { value: null, note: 'Waiting for the first frame' };
  }
  switch (metric) {
    case 'cpu':
      return current.cpuPercent === null
        ? { value: null, note: 'Not measured' }
        : { value: formatPercent(current.cpuPercent), note: '' };
    case 'mem':
      return {
        value: `${gib(system.mem_used_bytes)} / ${gib(system.mem_total_bytes)} GiB`,
        note: `${formatPercent(current.memPercent)} in use`,
      };
    case 'disk':
      return {
        value: formatThroughput(current.diskReadBps + current.diskWriteBps),
        note: `Read ${formatThroughput(current.diskReadBps)} · Write ${formatThroughput(current.diskWriteBps)}`,
      };
    case 'net':
      return current.netRxBps === null || current.netTxBps === null
        ? { value: null, note: networkAccessHint() }
        : {
            value: formatThroughput(current.netRxBps + current.netTxBps),
            note: `In ${formatThroughput(current.netRxBps)} · Out ${formatThroughput(current.netTxBps)}`,
          };
  }
}

function gib(bytes: number): string {
  return (bytes / 1024 ** 3).toFixed(1);
}

export interface Trend {
  points: number;
  seconds: number;
}

/** How far CPU moved between the oldest frame held and the one shown. */
export function cpuTrend({ points, current }: TelemetryViewState): Trend | null {
  const first = points[0];
  if (!first || !current || first.cpuPercent === null || current.cpuPercent === null) {
    return null;
  }
  const seconds = Math.round((current.timestampMs - first.timestampMs) / 1000);
  return seconds > 0 ? { points: current.cpuPercent - first.cpuPercent, seconds } : null;
}
