import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { InspectorDrawer } from '../components/InspectorDrawer';
import { ProcessTable } from '../components/ProcessTable';
import type { MergedProcessRow, TelemetryCapabilities } from '../ipc/types';

function makeRows(count: number, spikeIndex: number): MergedProcessRow[] {
  return Array.from({ length: count }, (_, i) => ({
    keyString: `${1000 + i}-100`,
    pid: 1000 + i,
    startTimeTicks: 100n,
    parentPid: 1,
    name: i === spikeIndex ? 'spike-worker' : `worker-${i}`,
    exePath: `/usr/bin/worker-${i}`,
    cmdline: `worker-${i} --daemon`,
    user: 'sysmon',
    groupOrContainer: i % 2 === 0 ? 'mock/docker-web' : 'mock/api.service',
    cpuUsagePercent: i === spikeIndex ? 95.0 : (i % 30) * 0.5,
    rssBytes: (32 + (i % 128)) * 1024 * 1024,
    virtualBytes: 256 * 1024 * 1024,
    diskReadBps: 1024,
    diskWriteBps: 512,
    netRxBps: 0,
    netTxBps: 0,
    threadCount: 4,
    stateCode: i === spikeIndex ? 82 : 83,
    stateChar: i === spikeIndex ? 'R' : 'S',
    cpuHistory: [10, 20, 95],
  }));
}

const DEFAULT_CAPS: TelemetryCapabilities = {
  can_read_all_processes: true,
  has_per_pid_network: false,
  has_socket_table: false,
  can_suspend_resume: true,
  has_system_cpu: true,
  privilege_mode: 'StandardUser',
};

describe('ProcessTable virtualization, grouping & InspectorDrawer', () => {
  it('puts the spike process first when sorted by CPU desc and renders fewer than 60 DOM rows for 1000 processes', () => {
    const rows = makeRows(1000, 742);
    const onSelect = vi.fn();

    render(
      <ProcessTable
        rows={rows}
        capabilities={DEFAULT_CAPS}
        selectedKey={null}
        groupByContainer={false}
        sortField="cpu"
        sortDirection="desc"
        onSortChange={vi.fn()}
        onSelectRow={onSelect}
      />,
    );

    const renderedRows = screen.getAllByTestId('process-row');
    expect(renderedRows.length).toBeLessThan(60);
    expect(renderedRows[0]).toHaveTextContent('spike-worker');
    expect(renderedRows[0]).toHaveTextContent('95.0%');
    expect(renderedRows[0]).toHaveTextContent('n/a');
  });

  it('groups processes by container/service and supports collapsing groups', () => {
    const rows = makeRows(6, 0);
    render(
      <ProcessTable
        rows={rows}
        capabilities={DEFAULT_CAPS}
        selectedKey={null}
        groupByContainer={true}
        sortField="cpu"
        sortDirection="desc"
        onSortChange={vi.fn()}
        onSelectRow={vi.fn()}
      />,
    );

    const dockerGroup = screen.getByText(/mock\/docker-web \(3\)/i);
    expect(dockerGroup).toBeInTheDocument();
    expect(screen.getAllByTestId('process-row')).toHaveLength(6);

    fireEvent.click(dockerGroup);
    expect(screen.getAllByTestId('process-row')).toHaveLength(3);
  });

  it('shows Not available yet for sockets/threads and dispatches Freeze/Kill actions in InspectorDrawer', () => {
    const [row] = makeRows(1, 0);
    const onAction = vi.fn();
    const onClose = vi.fn();

    render(
      <InspectorDrawer
        row={row}
        hasPerPidNet={false}
        onAction={onAction}
        onClose={onClose}
      />,
    );

    expect(screen.getByText(/Not available yet/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Freeze/i }));
    expect(onAction).toHaveBeenCalledWith(row.pid, 'suspend');
    fireEvent.click(screen.getByRole('button', { name: /Force Kill/i }));
    expect(onAction).toHaveBeenCalledWith(row.pid, 'kill');
  });
});
