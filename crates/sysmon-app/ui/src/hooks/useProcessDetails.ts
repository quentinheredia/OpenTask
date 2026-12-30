import { useEffect, useState } from 'react';
import type { MergedProcessRow, ProcessDetails } from '../ipc/types';

const REFRESH_MS = 2000;

export type ProcessDetailsState =
  | { status: 'loading' }
  | { status: 'ready'; details: ProcessDetails }
  | { status: 'error'; message: string }
  /** The scrubber shows a past frame; details exist only for now. */
  | { status: 'past' };

export type FetchProcessDetails = (
  pid: number,
  startTimeTicks: bigint,
) => Promise<ProcessDetails>;

/** The inspected process's sockets and threads, re-read while it stays selected. */
export function useProcessDetails(
  fetchDetails: FetchProcessDetails,
  row: MergedProcessRow | null,
  isLive: boolean,
): ProcessDetailsState {
  const [state, setState] = useState<ProcessDetailsState>({ status: 'loading' });
  const pid = row?.pid;
  const startTimeTicks = row?.startTimeTicks;

  useEffect(() => {
    if (pid === undefined || startTimeTicks === undefined || !isLive) {
      return;
    }
    let cancelled = false;
    let timer: number | undefined;
    setState({ status: 'loading' });

    const refresh = async () => {
      let next: ProcessDetailsState;
      try {
        next = { status: 'ready', details: await fetchDetails(pid, startTimeTicks) };
      } catch (err) {
        next = { status: 'error', message: err instanceof Error ? err.message : String(err) };
      }
      if (!cancelled) {
        setState(next);
        timer = window.setTimeout(() => void refresh(), REFRESH_MS);
      }
    };
    void refresh();

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [fetchDetails, pid, startTimeTicks, isLive]);

  return isLive ? state : { status: 'past' };
}
