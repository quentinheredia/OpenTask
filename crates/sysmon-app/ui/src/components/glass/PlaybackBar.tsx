import type { Playback } from '../../hooks/usePlayback';
import { HISTORY_RING_CAPACITY, type TelemetryViewState } from '../../store/telemetryStore';
import { AreaChart } from './AreaChart';
import { Icon, type IconName } from './icons';
import { metricChart } from './metricCharts';

const LAST_SLOT = HISTORY_RING_CAPACITY - 1;

export function PlaybackBar({ view, playback }: { view: TelemetryViewState; playback: Playback }) {
  const { isLive, isReplaying } = playback;
  const isMoving = isLive || isReplaying;
  return (
    <footer className="panel playback" aria-label="Playback">
      <div className="playback__buttons">
        <PlaybackButton icon="play" label="Play" disabled={isMoving} onClick={playback.play} />
        <PlaybackButton icon="pause" label="Pause" disabled={!isMoving} onClick={playback.pause} />
        <PlaybackButton icon="stepBack" label="Previous frame" onClick={playback.stepBack} />
        <PlaybackButton icon="stepForward" label="Next frame" disabled={isLive} onClick={playback.stepForward} />
      </div>
      <div className="playback__track">
        <AreaChart label="Recorded CPU" {...metricChart(view, 'cpu')} format={String} bare />
        <input
          type="range"
          aria-label="Time-travel scrubber"
          aria-valuetext={isLive ? 'Live' : `${view.framesBehind} frames ago`}
          min={-LAST_SLOT}
          max={0}
          step={1}
          disabled={view.ringLength < 2}
          value={-Math.min(LAST_SLOT, view.framesBehind)}
          onChange={(e) => {
            const framesBehind = -Number(e.target.value);
            if (framesBehind === 0) {
              playback.returnToLive();
            } else {
              playback.scrubTo(framesBehind);
            }
          }}
        />
        <div className="playback__ticks num" aria-hidden="true">
          <span>-60s</span>
          <span>-45s</span>
          <span>-30s</span>
          <span>-15s</span>
          <span>LIVE</span>
        </div>
      </div>
      <span className="chip num">60s buffer · {view.ringLength} frames</span>
      <button type="button" className="glass-btn" disabled={isLive} onClick={playback.returnToLive}>
        {isLive ? 'Live' : 'Return to LIVE'}
      </button>
    </footer>
  );
}

interface PlaybackButtonProps {
  icon: IconName;
  label: string;
  disabled?: boolean;
  onClick: () => void;
}

export function PlaybackButton({ icon, label, disabled = false, onClick }: PlaybackButtonProps) {
  return (
    <button type="button" className="icon-btn" aria-label={label} title={label} disabled={disabled} onClick={onClick}>
      <Icon name={icon} />
    </button>
  );
}
