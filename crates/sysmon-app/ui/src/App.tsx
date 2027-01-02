import { AndroidShell } from './components/AndroidShell';
import { DesktopShell } from './components/glass/DesktopShell';
import { Toasts } from './components/Toasts';
import { useTelemetry } from './hooks/useTelemetry';
import { useToasts } from './hooks/useToasts';
import { tauriBridge, type TelemetryBridge } from './ipc/bridge';
import type { MergedProcessRow, ProcessActionCommand } from './ipc/types';
import { describeActionFailure, isAndroid } from './utils/privilege';

interface AppProps {
  bridge?: TelemetryBridge;
}

export function App({ bridge = tauriBridge }: AppProps) {
  const { view, update, streamError, isDemo, fetchDetails, dispatchAction } = useTelemetry(bridge);
  const toasts = useToasts();
  const privilegeMode = view.capabilities?.privilege_mode;

  const handleAction = async (row: MergedProcessRow, action: ProcessActionCommand) => {
    try {
      await dispatchAction(row, action);
    } catch (err) {
      const target = `${row.name} (PID ${row.pid})`;
      toasts.show(describeActionFailure(action, target, err, privilegeMode ?? 'StandardUser'));
    }
  };

  const shell = {
    view,
    update,
    streamError,
    fetchDetails,
    onAction: (row: MergedProcessRow, action: ProcessActionCommand) => void handleAction(row, action),
  };

  return (
    <>
      {isAndroid(privilegeMode) ? (
        <AndroidShell bridge={bridge} {...shell} />
      ) : (
        <DesktopShell isDemo={isDemo} notify={toasts.show} {...shell} />
      )}
      <Toasts toasts={toasts.toasts} onDismiss={toasts.dismiss} />
    </>
  );
}

export default App;
