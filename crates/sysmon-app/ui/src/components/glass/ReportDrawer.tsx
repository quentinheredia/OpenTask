import { useEffect, useId, useRef, useState } from 'react';
import type { TelemetryViewState } from '../../store/telemetryStore';
import {
  exportFileName,
  framesCsv,
  reportMarkdown,
  summarizeFrames,
  type ReportFormat,
  type ReportSections,
} from '../../utils/exporters';
import { METRICS, type MetricId } from '../../utils/metrics';
import { Icon } from './icons';

const PRESETS = [20, 60, 120];
const SECTIONS: readonly MetricId[] = ['cpu', 'mem', 'disk', 'net'];
const ALL_SECTIONS: ReportSections = { cpu: true, mem: true, disk: true, net: true };
const FORMATS: readonly [ReportFormat, string][] = [
  ['md', 'Summary (.md)'],
  ['csv', 'Every frame (.csv)'],
];

export const DEFAULT_REPORT_FRAMES = 60;

interface ReportDrawerProps {
  view: TelemetryViewState;
  frameCount: number;
  onFrameCountChange: (frames: number) => void;
  onSave: (fileName: string, contents: string) => void;
  onClose: () => void;
}

/** Reports on the last frames up to the one shown, so a paused frame can be reported on. */
export function ReportDrawer({ view, frameCount, onFrameCountChange, onSave, onClose }: ReportDrawerProps) {
  const titleId = useId();
  const closeRef = useRef<HTMLButtonElement>(null);
  const [sections, setSections] = useState<ReportSections>(ALL_SECTIONS);
  const [format, setFormat] = useState<ReportFormat>('md');
  const points = lastFrames(view, frameCount);
  const first = points[0];
  const last = points[points.length - 1];
  const isEmpty = last === undefined || !SECTIONS.some((id) => sections[id]);

  useEffect(() => closeRef.current?.focus(), []);

  const generate = () => {
    if (last === undefined) {
      return;
    }
    const contents =
      format === 'csv' ? framesCsv(points, sections) : reportMarkdown(points, view.rows, sections);
    onSave(exportFileName('report', last.seq, format), contents);
  };

  return (
    <aside
      className="panel report"
      role="dialog"
      aria-labelledby={titleId}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          onClose();
        }
      }}
    >
      <div className="metric__head">
        <h2 id={titleId} className="panel__title">
          Generate system report
        </h2>
        <button ref={closeRef} type="button" className="icon-btn" aria-label="Close report" onClick={onClose}>
          <Icon name="close" />
        </button>
      </div>

      <label className="report__field">
        <span>
          Last <strong className="num">{frameCount}</strong> frames
        </span>
        <input
          type="range"
          min={1}
          max={PRESETS[PRESETS.length - 1]}
          value={frameCount}
          onChange={(e) => onFrameCountChange(Number(e.target.value))}
        />
      </label>
      <div className="segmented">
        {PRESETS.map((preset) => (
          <button
            key={preset}
            type="button"
            className="num"
            aria-pressed={frameCount === preset}
            onClick={() => onFrameCountChange(preset)}
          >
            {preset}
          </button>
        ))}
      </div>
      <p className="metric__note num">
        {first && last
          ? `Frames #${first.seq} to #${last.seq}, ${((last.timestampMs - first.timestampMs) / 1000).toFixed(1)}s${
              points.length < frameCount ? ` (only ${points.length} recorded so far)` : ''
            }`
          : 'No frames yet'}
      </p>

      <fieldset className="report__group">
        <legend>Include</legend>
        {SECTIONS.map((id) => (
          <label key={id}>
            <input
              type="checkbox"
              checked={sections[id]}
              onChange={(e) => setSections({ ...sections, [id]: e.target.checked })}
            />
            {METRICS[id].label}
          </label>
        ))}
      </fieldset>

      <fieldset className="report__group">
        <legend>Format</legend>
        {FORMATS.map(([value, name]) => (
          <label key={value}>
            <input type="radio" name="report-format" checked={format === value} onChange={() => setFormat(value)} />
            {name}
          </label>
        ))}
      </fieldset>

      <table className="report__preview num">
        <thead>
          <tr>
            <th scope="col">Metric</th>
            <th scope="col">Average</th>
            <th scope="col">Peak</th>
          </tr>
        </thead>
        <tbody>
          {summarizeFrames(points, sections).map(({ id, label, stats }) => (
            <tr key={id}>
              <th scope="row">{label}</th>
              <td>{stats?.average ?? 'n/a'}</td>
              <td>{stats?.peak ?? 'n/a'}</td>
            </tr>
          ))}
        </tbody>
      </table>

      <button type="button" className="glass-btn glass-btn--primary" disabled={isEmpty} onClick={generate}>
        <Icon name="download" size={14} />
        {format === 'csv' ? 'Export CSV' : 'Generate report'}
      </button>
    </aside>
  );
}

function lastFrames({ points, framesBehind }: TelemetryViewState, count: number) {
  const end = Math.max(0, points.length - framesBehind);
  return points.slice(Math.max(0, end - count), end);
}

/** The report the HUD saves with one click. */
export function defaultReport(view: TelemetryViewState): { fileName: string; contents: string } {
  return {
    fileName: exportFileName('report', view.inspectedFrameSeq ?? 0, 'md'),
    contents: reportMarkdown(lastFrames(view, DEFAULT_REPORT_FRAMES), view.rows, ALL_SECTIONS),
  };
}

export function defaultFramesCsv(view: TelemetryViewState): { fileName: string; contents: string } {
  return {
    fileName: exportFileName('report', view.inspectedFrameSeq ?? 0, 'csv'),
    contents: framesCsv(lastFrames(view, DEFAULT_REPORT_FRAMES), ALL_SECTIONS),
  };
}
