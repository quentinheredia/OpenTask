import { useCallback, useEffect, useRef, useState } from 'react';
import type { TelemetryBridge } from '../ipc/bridge';
import { decodeSystemSnapshot } from '../ipc/decoder';
import { createDemoDetails, createDemoSnapshot } from '../ipc/demo';
import type { MergedProcessRow, ProcessActionCommand } from '../ipc/types';
import { HISTORY_RING_CAPACITY, TelemetryStore, type TelemetryViewState } from '../store/telemetryStore';
import type { FetchProcessDetails } from './useProcessDetails';

const DEMO_STEP_MS = 500;

/** One window's stream of frames, and what may be asked of the processes in it. */
export function useTelemetry(bridge: TelemetryBridge) {
  const [store] = useState(() => new TelemetryStore());
  const [view, setView] = useState<TelemetryViewState>(() => store.getViewState());
  const [streamError, setStreamError] = useState<string | null>(null);
  const demoSuspended = useRef(new Set<number>());
  const demoKilled = useRef(new Set<number>());
  const isDemo = !bridge.isTauriRuntime();

  /** Shows what a change to the store did. */
  const update = useCallback(
    (change: (store: TelemetryStore) => void) => {
      change(store);
      setView(store.getViewState());
    },
    [store],
  );

  useEffect(() => {
    let disposed = false;
    let unsubscribe: (() => void) | null = null;
    let demoTimer: number | undefined;

    const startStream = async () => {
      try {
        const stop = await bridge.subscribeTelemetry((bytes) => {
          if (!disposed) {
            update((s) => s.ingestSnapshot(decodeSystemSnapshot(bytes)));
          }
        });
        if (disposed) {
          stop();
          return;
        }
        unsubscribe = stop;
        const [catalog, history] = await Promise.all([
          bridge.getStaticCatalog(),
          bridge.getHistory(),
        ]);
        if (!disposed) {
          update((s) => {
            s.seedStaticCatalog(catalog);
            s.seedHistory(history);
          });
        }
      } catch (err) {
        if (!disposed) {
          setStreamError(err instanceof Error ? err.message : String(err));
        }
      }
    };

    const startDemo = () => {
      let tick = 0;
      const ingestNext = (timestampMs: number) => {
        const snapshot = createDemoSnapshot(tick, demoSuspended.current, demoKilled.current);
        store.ingestSnapshot(snapshot, timestampMs);
        tick += 1;
      };
      const now = Date.now();
      for (let age = HISTORY_RING_CAPACITY - 1; age >= 0; age -= 1) {
        ingestNext(now - age * DEMO_STEP_MS);
      }
      setView(store.getViewState());
      demoTimer = window.setInterval(() => update(() => ingestNext(Date.now())), DEMO_STEP_MS);
    };

    if (isDemo) {
      startDemo();
    } else {
      void startStream();
    }

    return () => {
      disposed = true;
      unsubscribe?.();
      window.clearInterval(demoTimer);
    };
  }, [bridge, store, update, isDemo]);

  const fetchDetails = useCallback<FetchProcessDetails>(
    (pid, startTimeTicks) =>
      isDemo
        ? Promise.resolve(createDemoDetails(pid))
        : bridge.getProcessDetails(pid, startTimeTicks),
    [bridge, isDemo],
  );

  const dispatchAction = useCallback(
    async (row: MergedProcessRow, action: ProcessActionCommand) => {
      if (!isDemo) {
        await bridge.dispatchProcessAction(row.pid, row.startTimeTicks, action);
      } else if (action === 'suspend') {
        demoSuspended.current.add(row.pid);
      } else if (action === 'resume') {
        demoSuspended.current.delete(row.pid);
      } else if (action === 'terminate' || action === 'kill') {
        demoKilled.current.add(row.pid);
      }
    },
    [bridge, isDemo],
  );

  return { view, update, streamError, isDemo, fetchDetails, dispatchAction };
}

export type UpdateStore = ReturnType<typeof useTelemetry>['update'];
