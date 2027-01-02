import type { TelemetryCapabilities } from '../../ipc/types';
import type { TelemetryViewState } from '../../store/telemetryStore';
import { elevationHint, PRIVILEGE_LABELS } from '../../utils/privilege';

const CAPABILITIES: readonly [keyof TelemetryCapabilities, string, string][] = [
  ['can_read_all_processes', 'Every process', 'List the processes of all users, not only yours'],
  ['has_system_cpu', 'System CPU', 'Total and per-core utilization'],
  ['has_per_pid_network', 'Network per process', 'Bytes in and out of each process'],
  ['has_socket_table', 'Open sockets', 'Connections of a process in the inspector'],
  ['can_suspend_resume', 'Freeze and thaw', 'Suspend a process and let it go on'],
];

export function PrivilegesPage({ view }: { view: TelemetryViewState }) {
  const { capabilities } = view;
  if (capabilities === null) {
    return <p className="empty-note">Waiting for the first frame.</p>;
  }
  const isElevated = capabilities.privilege_mode === 'ElevatedAdminOrRoot';
  return (
    <>
      <h1 className="page-title">Privileges</h1>
      <section className="panel" aria-label="Privilege mode">
        <h2 className="panel__title">Running as</h2>
        <div className="metric__value">{PRIVILEGE_LABELS[capabilities.privilege_mode]}</div>
        <p className="metric__note">
          {isElevated ? 'sysmon has all the rights it can use.' : elevationHint()}
        </p>
      </section>
      <section className="panel" aria-label="What sysmon can do">
        <h2 className="panel__title">What sysmon can do now</h2>
        <ul className="capabilities">
          {CAPABILITIES.map(([key, name, description]) => (
            <li key={key}>
              <span>
                <strong>{name}</strong>
                <span className="muted">{description}</span>
              </span>
              <span className={`status-chip ${capabilities[key] ? 'status-chip--on' : ''}`}>
                {capabilities[key] ? 'Available' : 'Not available'}
              </span>
            </li>
          ))}
        </ul>
      </section>
    </>
  );
}
