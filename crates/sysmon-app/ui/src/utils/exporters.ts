import type { MergedProcessRow, TelemetryCapabilities } from '../ipc/types';
import type { FramePoint } from '../store/telemetryStore';
import { formatBytes, isMeasured } from './format';
import { formatPercent, formatThroughput, METRICS, topConsumers, type MetricId } from './metrics';

export type ReportFormat = 'csv' | 'md';
export type ReportSections = Record<MetricId, boolean>;

type Cell = string | number | null;

/**
 * A process picks its own name, so text that a spreadsheet would run as a
 * formula is made plain with a leading apostrophe.
 */
function csvCell(value: Cell): string {
  if (value === null) {
    return '';
  }
  if (typeof value === 'number') {
    return String(value);
  }
  const plain = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(plain) ? `"${plain.replaceAll('"', '""')}"` : plain;
}

function toCsv(rows: readonly (readonly Cell[])[]): string {
  return rows.map((row) => `${row.map(csvCell).join(',')}\r\n`).join('');
}

/** The processes of one frame. Readings that are not there are left empty, not 0. */
export function processesCsv(
  rows: readonly MergedProcessRow[],
  capabilities: TelemetryCapabilities | null,
): string {
  const hasNet = capabilities?.has_per_pid_network ?? false;
  const header = [
    'pid', 'name', 'user', 'group', 'state', 'cpu_percent', 'rss_bytes', 'virtual_bytes',
    'disk_read_bytes_per_sec', 'disk_write_bytes_per_sec',
    'net_rx_bytes_per_sec', 'net_tx_bytes_per_sec', 'threads',
  ];
  return toCsv([
    header,
    ...rows.map((row) => {
      const measured = (value: number) => (isMeasured(row.stateChar) ? value : null);
      const net = (value: number) => (hasNet ? value : null);
      return [
        row.pid, row.name, row.user, row.groupOrContainer, row.stateChar,
        measured(round(row.cpuUsagePercent)), measured(row.rssBytes), measured(row.virtualBytes),
        measured(row.diskReadBps), measured(row.diskWriteBps),
        net(row.netRxBps), net(row.netTxBps), measured(row.threadCount),
      ];
    }),
  ]);
}

const FRAME_COLUMNS: Record<MetricId, readonly [string, (point: FramePoint) => number | null][]> = {
  cpu: [['cpu_percent', (p) => (p.cpuPercent === null ? null : round(p.cpuPercent))]],
  mem: [
    ['mem_used_bytes', (p) => Math.round(p.memUsedBytes)],
    ['mem_percent', (p) => round(p.memPercent)],
  ],
  disk: [
    ['disk_read_bytes_per_sec', (p) => p.diskReadBps],
    ['disk_write_bytes_per_sec', (p) => p.diskWriteBps],
  ],
  net: [
    ['net_rx_bytes_per_sec', (p) => p.netRxBps],
    ['net_tx_bytes_per_sec', (p) => p.netTxBps],
  ],
};

const METRIC_ORDER: readonly MetricId[] = ['cpu', 'mem', 'disk', 'net'];

export function framesCsv(points: readonly FramePoint[], sections: ReportSections): string {
  const columns = METRIC_ORDER.filter((id) => sections[id]).flatMap((id) => FRAME_COLUMNS[id]);
  return toCsv([
    ['frame', 'time', ...columns.map(([name]) => name)],
    ...points.map((point) => [
      point.seq,
      new Date(point.timestampMs).toISOString(),
      ...columns.map(([, read]) => read(point)),
    ]),
  ]);
}

export interface MetricSummary {
  id: MetricId;
  label: string;
  /** `null` when nothing measured it. */
  stats: { average: string; peak: string; low: string } | null;
}

const SUMMARY_READINGS: Record<
  MetricId,
  { read: (point: FramePoint) => number | null; format: (value: number) => string }
> = {
  cpu: { read: (p) => p.cpuPercent, format: formatPercent },
  mem: { read: (p) => p.memUsedBytes, format: formatBytes },
  disk: { read: (p) => p.diskReadBps + p.diskWriteBps, format: formatThroughput },
  net: {
    read: (p) => (p.netRxBps === null || p.netTxBps === null ? null : p.netRxBps + p.netTxBps),
    format: formatThroughput,
  },
};

export function summarizeFrames(
  points: readonly FramePoint[],
  sections: ReportSections,
): MetricSummary[] {
  return METRIC_ORDER.filter((id) => sections[id]).map((id) => {
    const { read, format } = SUMMARY_READINGS[id];
    const values = points.map(read).filter((value) => value !== null);
    return {
      id,
      label: METRICS[id].label,
      stats:
        values.length === 0
          ? null
          : {
              average: format(values.reduce((sum, value) => sum + value, 0) / values.length),
              peak: format(Math.max(...values)),
              low: format(Math.min(...values)),
            },
    };
  });
}

const TOP_IN_REPORT = 5;

export function reportMarkdown(
  points: readonly FramePoint[],
  rows: readonly MergedProcessRow[],
  sections: ReportSections,
): string {
  const first = points[0];
  const last = points[points.length - 1];
  if (first === undefined || last === undefined) {
    return '# sysmon system report\n\nNo frames were recorded.\n';
  }
  const time = (point: FramePoint) => new Date(point.timestampMs).toISOString();
  const summaries = summarizeFrames(points, sections);
  const lines = [
    '# sysmon system report',
    '',
    `Frames ${first.seq} to ${last.seq} (${points.length}), ${time(first)} to ${time(last)}.`,
    '',
    '| Metric | Average | Peak | Low |',
    '|---|---|---|---|',
    ...summaries.map(({ label, stats }) =>
      stats
        ? `| ${label} | ${stats.average} | ${stats.peak} | ${stats.low} |`
        : `| ${label} | not measured | | |`,
    ),
  ];
  if (sections.disk || sections.net) {
    lines.push('', 'Disk and network are sums over the processes that sysmon can read.');
  }
  for (const { id, label } of summaries) {
    const top = topConsumers(rows, id, TOP_IN_REPORT);
    if (top.length > 0) {
      const { valueOf, format } = METRICS[id];
      lines.push('', `## Top ${label} at frame ${last.seq}`, '', '| PID | Process | Reading |', '|---|---|---|');
      lines.push(...top.map((row) => `| ${row.pid} | ${markdownCell(row.name)} | ${format(valueOf(row))} |`));
    }
  }
  return `${lines.join('\n')}\n`;
}

function markdownCell(text: string): string {
  return text.replace(/[\\|`<>[\]*_]/g, '\\$&').replace(/[\r\n]+/g, ' ');
}

export function exportFileName(kind: 'processes' | 'report', frameSeq: number, format: ReportFormat) {
  const stamp = new Date().toISOString().slice(0, 19).replaceAll(':', '-');
  return `sysmon-${kind}-frame-${frameSeq}-${stamp}.${format}`;
}

function round(value: number): number {
  return Math.round(value * 100) / 100;
}
