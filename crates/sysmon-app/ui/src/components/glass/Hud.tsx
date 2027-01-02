import { useMemo, useState } from 'react';
import { version } from '../../../package.json';
import { useSaveExport } from '../../hooks/useExports';
import { usePlayback } from '../../hooks/usePlayback';
import { useTelemetry } from '../../hooks/useTelemetry';
import { useToasts } from '../../hooks/useToasts';
import { tauriBridge, type TelemetryBridge } from '../../ipc/bridge';
import { closeHud, setHudPinned, showMain } from '../../ipc/desktop';
import type { TelemetryViewState } from '../../store/telemetryStore';
import { METRICS, topConsumers, type MetricId } from '../../utils/metrics';
import { PRIVILEGE_LABELS } from '../../utils/privilege';
import { Toasts } from '../Toasts';
import { AreaChart } from './AreaChart';
import { StreamBadge } from './DesktopShell';
import { Icon, type IconName } from './icons';
import { metricChart } from './metricCharts';
import { readingOf } from './readings';
import { defaultFramesCsv, defaultReport } from './ReportDrawer';

const ROWS: readonly [MetricId, string][] = [
  ['cpu', 'CPU'],
  ['mem', 'MEM'],
  ['disk', 'DISK'],
  ['net', 'NET'],
];
const EXPANDED_PIDS = 5;

/** The whole content of the small always-on-top window. */
export function Hud({ bridge = tauriBridge }: { bridge?: TelemetryBridge }) {
  const { view, update, isDemo, streamError } = useTelemetry(bridge);
  const playback = usePlayback(view, update);
  const toasts = useToasts();
  const save = useSaveExport(toasts.show);
  const [isPinned, setIsPinned] = useState(true);
  const [expanded, setExpanded] = useState<MetricId | null>(null);
  const privilegeMode = view.capabilities?.privilege_mode;

  const attempt = (action: Promise<void>) =>
    void action.catch((err) => toasts.show(err instanceof Error ? err.message : String(err)));
  const togglePin = () =>
    attempt(setHudPinned(!isPinned).then(() => setIsPinned(!isPinned)));
  const isMoving = playback.isLive || playback.isReplaying;

  return (
    <div className="glass hud">
      <header className="hud__head" data-tauri-drag-region>
        <Icon name="chip" size={24} />
        <div className="hud__brand" data-tauri-drag-region>
          <strong>sysmon</strong>
          <StreamBadge isDemo={isDemo} isLive={playback.isLive} hasFailed={streamError !== null} />
        </div>
        <span className="chip num">
          F#{view.inspectedFrameSeq?.toLocaleString('en-US') ?? '–'} · {view.stepMs ?? '–'}ms
        </span>
        <HudButton
          icon="pin"
          label={isPinned ? 'Let other windows cover this' : 'Keep on top'}
          isPressed={isPinned}
          onClick={togglePin}
        />
        <HudButton icon="close" label="Close HUD" onClick={() => attempt(closeHud())} />
      </header>

      <div className="hud__rows">
        {ROWS.map(([metric, name]) => (
          <HudRow
            key={metric}
            metric={metric}
            name={name}
            view={view}
            isExpanded={expanded === metric}
            onToggle={() => setExpanded(expanded === metric ? null : metric)}
          />
        ))}
      </div>

      <footer className="hud__foot">
        <HudButton
          icon={isMoving ? 'pause' : 'play'}
          label={isMoving ? 'Pause' : 'Play'}
          onClick={isMoving ? playback.pause : playback.play}
        />
        <HudButton icon="stepBack" label="Previous frame" onClick={playback.stepBack} />
        <HudButton icon="stepForward" label="Next frame" disabled={playback.isLive} onClick={playback.stepForward} />
        <HudButton
          icon="csv"
          label="Save the last 60 frames as CSV"
          onClick={() => {
            const { fileName, contents } = defaultFramesCsv(view);
            void save(fileName, contents);
          }}
        />
        <HudButton
          icon="report"
          label="Save a report of the last 60 frames"
          onClick={() => {
            const { fileName, contents } = defaultReport(view);
            void save(fileName, contents);
          }}
        />
        <HudButton icon="expand" label="Open the main window" onClick={() => attempt(showMain())} />
        {playback.isLive ? (
          <span className="hud__version muted">
            v{version}
            {privilegeMode ? ` · ${PRIVILEGE_LABELS[privilegeMode].toLowerCase()}` : ''}
          </span>
        ) : (
          <button type="button" className="glass-btn glass-btn--small hud__version" onClick={playback.returnToLive}>
            Return to LIVE
          </button>
        )}
      </footer>
      <Toasts toasts={toasts.toasts} onDismiss={toasts.dismiss} />
    </div>
  );
}

interface HudRowProps {
  metric: MetricId;
  name: string;
  view: TelemetryViewState;
  isExpanded: boolean;
  onToggle: () => void;
}

function HudRow({ metric, name, view, isExpanded, onToggle }: HudRowProps) {
  const { valueOf, format, color } = METRICS[metric];
  const chart = useMemo(() => metricChart(view, metric), [view, metric]);
  const top = useMemo(() => topConsumers(view.rows, metric, EXPANDED_PIDS), [view.rows, metric]);
  // "18.4 / 64.00 GiB" is too wide here.
  const value = metric === 'mem' && view.system ? format(view.system.mem_used_bytes) : readingOf(view, metric).value;
  return (
    <section className="hud-row" aria-label={METRICS[metric].label}>
      <button type="button" className="hud-row__main" aria-expanded={isExpanded} onClick={onToggle}>
        <span className="hud-row__name">{name}</span>
        <span className="hud-row__top num">
          {top[0] ? `Top: ${top[0].name} · ${format(valueOf(top[0]))}` : null}
        </span>
        <span className="hud-row__value num">{value ?? 'n/a'}</span>
        <AreaChart label={name} {...chart} format={format} framesBehind={view.framesBehind} bare />
      </button>
      {isExpanded ? (
        <ul className="hud-row__pids num">
          {top.map((row) => (
            <li key={row.keyString}>
              <span className="muted">{row.pid}</span>
              <span className="hud-row__pid-name">{row.name}</span>
              <span style={{ color }}>{format(valueOf(row))}</span>
            </li>
          ))}
          {top.length === 0 ? <li className="muted">{readingOf(view, metric).value === null ? readingOf(view, metric).note : 'Idle'}</li> : null}
        </ul>
      ) : null}
    </section>
  );
}

interface HudButtonProps {
  icon: IconName;
  label: string;
  isPressed?: boolean;
  disabled?: boolean;
  onClick: () => void;
}

function HudButton({ icon, label, isPressed, disabled = false, onClick }: HudButtonProps) {
  return (
    <button
      type="button"
      className="icon-btn"
      aria-label={label}
      title={label}
      aria-pressed={isPressed}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} />
    </button>
  );
}
