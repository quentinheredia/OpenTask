import { useEffect, useState } from 'react';
import { tauriBridge } from './ipc/bridge';
import { decodeSystemSnapshot } from './ipc/decoder';
import { TelemetryStore, type TelemetryViewState } from './store/telemetryStore';

export default function App() {
  const [store] = useState(() => new TelemetryStore());
  const [view, setView] = useState<TelemetryViewState>(() => store.getViewState());

  useEffect(() => {
    if (!tauriBridge.isTauriRuntime()) {
      return;
    }
    let unsub: (() => void) | null = null;
    void (async () => {
      unsub = await tauriBridge.subscribeTelemetry((bytes) => {
        store.ingestSnapshot(decodeSystemSnapshot(bytes));
        setView(store.getViewState());
      });
      const [catalog, history] = await Promise.all([
        tauriBridge.getStaticCatalog(),
        tauriBridge.getHistory(),
      ]);
      store.seedStaticCatalog(catalog);
      store.seedHistory(history);
      setView(store.getViewState());
    })();
    return () => {
      unsub?.();
    };
  }, [store]);

  return (
    <main style={{ background: '#090A0F', color: '#F0F4F8', minHeight: '100vh', padding: 24 }}>
      <h1>sysmon</h1>
      <p>{view.rows.length} processes loaded</p>
    </main>
  );
}
