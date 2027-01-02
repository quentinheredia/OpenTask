import type { MergedProcessRow, ProcessActionCommand } from '../../ipc/types';
import type { TelemetryViewState } from '../../store/telemetryStore';

export type Page = 'Overview' | 'Performance' | 'Network' | 'Processes' | 'Privileges';

export interface PageProps {
  view: TelemetryViewState;
  onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void;
  /** Opens a process in the inspector. */
  onInspect: (row: MergedProcessRow) => void;
}
