interface TimeTravelScrubberProps {
  isScrubbing: boolean;
  scrubSeconds: number;
  ringLength: number;
  inspectedFrameSeq: number | null;
  onScrub: (seconds: number) => void;
  onReturnLive: () => void;
}

export function TimeTravelScrubber({
  isScrubbing,
  scrubSeconds,
  ringLength,
  inspectedFrameSeq,
  onScrub,
  onReturnLive,
}: TimeTravelScrubberProps) {
  const maxWindowSecs = 60;
  const hasHistory = ringLength > 1;

  return (
    <section className="scrubber-bar" aria-label="Time-travel telemetry scrubber">
      <span className={`badge ${isScrubbing ? 'badge--scrub' : 'badge--live'}`}>
        {isScrubbing ? `PAUSED ${scrubSeconds}s` : 'LIVE'}
      </span>
      <span className="muted num" style={{ fontSize: '11px', minWidth: '42px' }}>
        -60s
      </span>
      <input
        type="range"
        className="scrubber-slider"
        aria-label="Time-travel scrubber"
        min={-maxWindowSecs}
        max={0}
        step={1}
        disabled={!hasHistory}
        value={isScrubbing ? scrubSeconds : 0}
        onChange={(e) => {
          const next = Number(e.target.value);
          if (next >= 0) {
            onReturnLive();
          } else {
            onScrub(next);
          }
        }}
      />
      <span className="num muted" style={{ fontSize: '11px', minWidth: '88px', textAlign: 'right' }}>
        {inspectedFrameSeq !== null ? `frame #${inspectedFrameSeq}` : 'waiting'}
      </span>
      <button
        type="button"
        className={`btn ${!isScrubbing ? 'btn--active' : ''}`}
        onClick={onReturnLive}
      >
        Live
      </button>
    </section>
  );
}

