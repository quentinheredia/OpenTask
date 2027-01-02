import { useEffect, useState } from 'react';
import type { TelemetryViewState } from '../store/telemetryStore';
import type { UpdateStore } from './useTelemetry';

const DEFAULT_STEP_MS = 500;

/** Pausing, stepping through, and replaying the frames held. */
export function usePlayback(view: TelemetryViewState, update: UpdateStore) {
  const [isReplaying, setIsReplaying] = useState(false);
  const isLive = !view.isScrubbing;
  const stepMs = view.stepMs ?? DEFAULT_STEP_MS;

  useEffect(() => {
    if (!isReplaying) {
      return;
    }
    const timer = window.setInterval(() => update((s) => s.stepFrames(1)), stepMs);
    return () => window.clearInterval(timer);
  }, [isReplaying, stepMs, update]);

  const hold = (change: Parameters<UpdateStore>[0]) => () => {
    setIsReplaying(false);
    update(change);
  };

  return {
    isLive,
    isReplaying,
    /** From the newest frame there is nothing to replay, so this resumes the stream. */
    play: () => {
      if (view.framesBehind === 0) {
        update((s) => s.returnToLive());
      } else {
        setIsReplaying(true);
      }
    },
    pause: hold((s) => (isLive ? s.pause() : undefined)),
    stepBack: hold((s) => s.stepFrames(-1)),
    stepForward: hold((s) => s.stepFrames(1)),
    scrubTo: (framesBehind: number) => hold((s) => s.scrubToFramesBehind(framesBehind))(),
    returnToLive: hold((s) => s.returnToLive()),
  };
}

export type Playback = ReturnType<typeof usePlayback>;
