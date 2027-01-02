import type { ReactNode } from 'react';
import type { ProcessDetailsState } from '../hooks/useProcessDetails';
import type { ProcessDetails, SocketInfo, SocketProtocol, ThreadInfo } from '../ipc/types';
import { formatCpuTime, stateLabel } from '../utils/format';

/** A busy server can hold thousands of sockets; the list is redrawn every refresh. */
const MAX_ROWS = 200;

const PROTOCOL_LABELS: Record<SocketProtocol, string> = {
  Tcp: 'TCP',
  Tcp6: 'TCP6',
  Udp: 'UDP',
  Udp6: 'UDP6',
};

export function ProcessDetailsPanel({ state }: { state: ProcessDetailsState }) {
  if (state.status !== 'ready') {
    return <p className="muted details-note">{statusNote(state)}</p>;
  }
  return (
    <div className="details-grid">
      <Sockets sockets={state.details.sockets} />
      <Threads threads={state.details.threads} />
    </div>
  );
}

export function statusNote(state: Exclude<ProcessDetailsState, { status: 'ready' }>): string {
  switch (state.status) {
    case 'loading':
      return 'Reading sockets and threads…';
    case 'past':
      return 'Sockets and threads are not recorded in history. Return to live to see them.';
    case 'error':
      return `Sockets and threads could not be read: ${state.message}`;
  }
}

export function Sockets({ sockets }: { sockets: ProcessDetails['sockets'] }) {
  if (sockets === null) {
    return (
      <DetailsList title="Open sockets">
        <p className="muted details-note">Reading this process's sockets needs elevated privileges.</p>
      </DetailsList>
    );
  }
  return (
    <DetailsList title={`Open sockets (${sockets.length})`}>
      {sockets.length === 0 ? <p className="muted details-note">No open sockets.</p> : null}
      <ul className="details-rows num">
        {sockets.slice(0, MAX_ROWS).map((socket, index) => (
          <SocketRow key={index} socket={socket} />
        ))}
      </ul>
      <Overflow total={sockets.length} />
    </DetailsList>
  );
}

function SocketRow({ socket }: { socket: SocketInfo }) {
  return (
    <li className="details-row" data-testid="socket-row">
      <span className="muted details-row__tag">{PROTOCOL_LABELS[socket.protocol]}</span>
      <span className="details-row__main">
        {socket.local_addr}
        {socket.remote_addr !== null ? ` → ${socket.remote_addr}` : ''}
      </span>
      <span className="muted">{socket.state ?? ''}</span>
    </li>
  );
}

function Threads({ threads }: { threads: ThreadInfo[] }) {
  return (
    <DetailsList title={`Threads (${threads.length}), by CPU time`}>
      <ul className="details-rows num">
        {threads.slice(0, MAX_ROWS).map((thread) => (
          <li key={thread.tid} className="details-row" data-testid="thread-row">
            <span className="muted details-row__tag">
              {stateLabel(String.fromCharCode(thread.state_code))}
            </span>
            <span className="details-row__main">TID {thread.tid}</span>
            <span>{formatCpuTime(thread.cpu_time_ms)}</span>
          </li>
        ))}
      </ul>
      <Overflow total={threads.length} />
    </DetailsList>
  );
}

function Overflow({ total }: { total: number }) {
  return total > MAX_ROWS ? (
    <p className="muted details-note">and {total - MAX_ROWS} more</p>
  ) : null;
}

function DetailsList({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="details-list" aria-label={title}>
      <h3 className="inspector-kv__label details-list__title">{title}</h3>
      <div className="details-list__body">{children}</div>
    </section>
  );
}
