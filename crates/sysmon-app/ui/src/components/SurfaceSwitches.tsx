import { useEffect, useState } from 'react';
import type { TelemetryBridge } from '../ipc/bridge';
import type { Surface, Surfaces } from '../ipc/types';

const SURFACES: Array<{ surface: Surface; name: string; note: string }> = [
  {
    surface: 'card',
    name: 'Lock screen card',
    note: 'A silent notification. Anyone who sees the locked phone can read it.',
  },
  {
    surface: 'overlay',
    name: 'Floating overlay',
    note: 'RAM, battery temperature and download rate over other apps. Drag it anywhere.',
  },
];

/** Switches for what sysmon shows outside its own window. Both are off at first. */
export function SurfaceSwitches({ bridge }: { bridge: TelemetryBridge }) {
  const [surfaces, setSurfaces] = useState<Surfaces | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    // Either can also be switched off from its notification, behind the app.
    const load = () => {
      if (document.visibilityState !== 'visible') {
        return;
      }
      bridge.getSurfaces().then(
        (now) => !disposed && setSurfaces(now),
        (err) => !disposed && setProblem(String(err)),
      );
    };
    load();
    document.addEventListener('visibilitychange', load);
    return () => {
      disposed = true;
      document.removeEventListener('visibilitychange', load);
    };
  }, [bridge]);

  if (!surfaces) {
    return null;
  }

  const toggle = async (surface: Surface, on: boolean) => {
    setProblem(null);
    try {
      setSurfaces(await bridge.setSurface(surface, on));
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <section className="surfaces" aria-label="Outside the app">
      {SURFACES.map(({ surface, name, note }) => (
        <label key={surface} className="surface-row">
          <span>
            {name}
            <span className="device-note" style={{ display: 'block' }} id={`${surface}-note`}>
              {note}
            </span>
          </span>
          <input
            type="checkbox"
            role="switch"
            aria-label={name}
            aria-describedby={`${surface}-note`}
            checked={surfaces[surface]}
            onChange={(event) => void toggle(surface, event.target.checked)}
          />
        </label>
      ))}
      {problem ? (
        <p role="alert" className="surface-row device-note">
          {problem}
        </p>
      ) : null}
    </section>
  );
}
