import { useCallback } from 'react';
import { saveExport } from '../ipc/desktop';
import type { ToastTone } from './useToasts';

export type Notify = (message: string, tone?: ToastTone) => void;

/** Saves a file, and says where it went or why it did not. */
export function useSaveExport(notify: Notify) {
  return useCallback(
    async (fileName: string, contents: string) => {
      try {
        notify(`Saved ${await saveExport(fileName, contents)}`, 'info');
      } catch (err) {
        notify(`Could not save ${fileName}: ${err instanceof Error ? err.message : String(err)}`);
      }
    },
    [notify],
  );
}
