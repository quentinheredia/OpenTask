import { describe, expect, it } from 'vitest';
import { decodeSystemSnapshot } from '../ipc/decoder';
import { TelemetryStore } from '../store/telemetryStore';
import { encodeTestSnapshot } from './testHelpers';

const SNAPSHOT = decodeSystemSnapshot(
  encodeTestSnapshot({ processCount: 2, slot0Cpu: 5, includeStatic: true }),
);

function storeWith(frames: number, stepMs = 500) {
  const store = new TelemetryStore();
  for (let i = 0; i < frames; i += 1) {
    store.ingestSnapshot(SNAPSHOT, i * stepMs);
  }
  return store;
}

describe('pausing and stepping', () => {
  it('holds a paused frame while new ones arrive behind it', () => {
    const store = storeWith(10);
    store.pause();
    store.ingestSnapshot(SNAPSHOT, 5000);
    expect(store.getViewState()).toMatchObject({
      isScrubbing: true,
      inspectedFrameSeq: 9,
      framesBehind: 1,
    });
    expect(store.getViewState().current?.seq).toBe(9);
  });

  it('steps one frame at a time and stops at both ends', () => {
    const store = storeWith(3);
    store.stepFrames(-1);
    expect(store.getViewState().inspectedFrameSeq).toBe(1);
    store.stepFrames(-5);
    expect(store.getViewState().inspectedFrameSeq).toBe(0);
    store.stepFrames(9);
    expect(store.getViewState()).toMatchObject({ inspectedFrameSeq: 2, isScrubbing: true });
    store.returnToLive();
    expect(store.getViewState().isScrubbing).toBe(false);
  });

  it('does nothing before the first frame', () => {
    const store = new TelemetryStore();
    store.pause();
    expect(store.getViewState()).toMatchObject({ isScrubbing: false, current: null, stepMs: null });
  });

  it('measures the step between frames', () => {
    expect(storeWith(5, 253).getViewState().stepMs).toBe(250);
    expect(storeWith(5, 498).getViewState().stepMs).toBe(500);
  });

  it('keeps 120 points, and has no network reading when nothing measures it', () => {
    const { points } = storeWith(130).getViewState();
    expect(points).toHaveLength(120);
    expect(points[0].seq).toBe(10);
    expect(points[0].netRxBps).toBeNull();
  });
});
