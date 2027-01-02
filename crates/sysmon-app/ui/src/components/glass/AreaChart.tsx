import { useId, useMemo, useState, type PointerEvent } from 'react';
import { HISTORY_RING_CAPACITY } from '../../store/telemetryStore';
import { smoothPath } from './chartPath';

const WIDTH = 1000;
const HEIGHT = 100;
const WINDOW_SECONDS = 60;
const AXIS_STEP_SECONDS = 10;
const LAST_SLOT = HISTORY_RING_CAPACITY - 1;

export interface ChartSeries {
  label: string;
  color: string;
  /** Oldest first. The last one is now. */
  values: readonly number[];
  dashed?: boolean;
}

interface AreaChartProps {
  label: string;
  series: readonly ChartSeries[];
  max: number;
  format: (value: number) => string;
  /** Marks the frame this many before the newest. */
  framesBehind?: number;
  /** Marks the peak and the average of the first series. */
  annotated?: boolean;
  /** Only the line, for small spaces. */
  bare?: boolean;
}

/** Sixty seconds of readings, with now at the right edge. */
export function AreaChart({
  label,
  series,
  max,
  format,
  framesBehind = 0,
  annotated = false,
  bare = false,
}: AreaChartProps) {
  const gradientId = useId();
  const [hoverBehind, setHoverBehind] = useState<number | null>(null);
  const shapes = useMemo(
    () => series.map(({ values }) => smoothPath(values.map((value, i) => plot(value, values.length - 1 - i, max)))),
    [series, max],
  );
  const primary = series[0]?.values ?? [];
  const latest = valueAt(primary, framesBehind);
  const hasHover = hoverBehind !== null && valueAt(primary, hoverBehind) !== undefined;

  const handlePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const fraction = box.width > 0 ? (e.clientX - box.left) / box.width : 1;
    setHoverBehind(Math.round((1 - Math.min(1, Math.max(0, fraction))) * LAST_SLOT));
  };

  return (
    <div className={`chart ${bare ? 'chart--bare' : ''}`}>
      <div
        className="chart__plot"
        role="img"
        aria-label={`${label}, last 60 seconds, ${latest === undefined ? 'no readings' : `now ${format(latest)}`}`}
        onPointerMove={bare ? undefined : handlePointerMove}
        onPointerLeave={() => setHoverBehind(null)}
      >
        <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
          <defs>
            {series.map(({ color }, i) => (
              <linearGradient key={i} id={`${gradientId}-${i}`} x1="0" x2="0" y1="0" y2="1">
                <stop offset="0" stopColor={color} stopOpacity={0.5} />
                <stop offset="1" stopColor={color} stopOpacity={0.03} />
              </linearGradient>
            ))}
          </defs>
          {series.map(({ color, values, dashed }, i) =>
            values.length > 1 ? (
              <g key={i}>
                <path
                  d={`${shapes[i]}L${WIDTH},${HEIGHT}L${plot(0, values.length - 1, max).x},${HEIGHT}Z`}
                  fill={`url(#${gradientId}-${i})`}
                />
                <path
                  d={shapes[i]}
                  fill="none"
                  stroke={color}
                  strokeWidth={1.75}
                  strokeDasharray={dashed ? '5 3' : undefined}
                  strokeLinejoin="round"
                  vectorEffect="non-scaling-stroke"
                />
              </g>
            ) : null,
          )}
        </svg>
        {bare ? null : <span className="chart__max num">{format(max)}</span>}
        {annotated ? <Annotations values={primary} max={max} format={format} /> : null}
        {framesBehind > 0 ? (
          <span className="chart__cursor" style={{ left: leftOf(framesBehind) }} />
        ) : null}
        {bare
          ? null
          : series.map(({ label: name, color, values }) => (
              <Dot key={name} color={color} values={values} behind={framesBehind} max={max} />
            ))}
        {hasHover ? (
          <>
            <span className="chart__hover" style={{ left: leftOf(hoverBehind) }} />
            <div
              className="chart__tooltip num"
              style={hoverBehind > LAST_SLOT / 2 ? { left: leftOf(hoverBehind) } : { right: `${(hoverBehind / LAST_SLOT) * 100}%` }}
            >
              <span className="muted">
                {hoverBehind === 0 ? 'now' : `-${((hoverBehind / LAST_SLOT) * WINDOW_SECONDS).toFixed(1)}s`}
              </span>
              {series.map(({ label: name, color, values }) => (
                <span key={name}>
                  <i className="swatch" style={{ background: color }} />
                  {name} {format(valueAt(values, hoverBehind) ?? 0)}
                </span>
              ))}
            </div>
          </>
        ) : null}
      </div>
      {bare ? null : <TimeAxis />}
    </div>
  );
}

function TimeAxis() {
  const ticks = Array.from(
    { length: WINDOW_SECONDS / AXIS_STEP_SECONDS + 1 },
    (_, i) => i * AXIS_STEP_SECONDS - WINDOW_SECONDS,
  );
  return (
    <div className="chart__axis num" aria-hidden="true">
      {ticks.map((seconds) => (
        <span key={seconds}>{seconds === 0 ? 'now' : `${seconds}s`}</span>
      ))}
    </div>
  );
}

interface DotProps {
  color: string;
  values: readonly number[];
  behind: number;
  max: number;
}

function Dot({ color, values, behind, max }: DotProps) {
  const value = valueAt(values, behind);
  return value === undefined ? null : (
    <span
      className="chart__dot"
      style={{ left: leftOf(behind), top: `${plot(value, behind, max).y}%`, background: color, color }}
    />
  );
}

/** Near the edges a centred label would be cut off. */
const LABEL_MARGIN_PERCENT = 7;

function Annotations({ values, max, format }: Pick<DotProps, 'values' | 'max'> & { format: (value: number) => string }) {
  if (values.length < 2) {
    return null;
  }
  const peak = Math.max(...values);
  const average = values.reduce((sum, value) => sum + value, 0) / values.length;
  const at = plot(peak, values.length - 1 - values.lastIndexOf(peak), max);
  const left = Math.min(100 - LABEL_MARGIN_PERCENT, Math.max(LABEL_MARGIN_PERCENT, (at.x / WIDTH) * 100));
  return (
    <>
      <span className="chart__average" style={{ top: `${plot(average, 0, max).y}%` }}>
        <span className="chart__tag num">Avg: {format(average)}</span>
      </span>
      <span className="chart__peak chart__tag num" style={{ left: `${left}%`, top: `${at.y}%` }}>
        Peak: {format(peak)}
      </span>
    </>
  );
}

function plot(value: number, behind: number, max: number) {
  const level = Math.min(1, Math.max(0, value / max));
  return { x: (1 - behind / LAST_SLOT) * WIDTH, y: (1 - level) * (HEIGHT - 4) + 2 };
}

function leftOf(behind: number): string {
  return `${(1 - Math.min(behind, LAST_SLOT) / LAST_SLOT) * 100}%`;
}

function valueAt(values: readonly number[], behind: number): number | undefined {
  return values[values.length - 1 - behind];
}
