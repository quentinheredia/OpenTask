import { render, screen } from '@testing-library/react';
import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { InspectorDrawer } from '../components/InspectorDrawer';
import { MobileTelemetrySheet } from '../components/MobileTelemetrySheet';
import { ProcessCards } from '../components/ProcessCards';
import { ProcessTable, type SortDirection, type SortField } from '../components/ProcessTable';
import { decodeSystemSnapshot } from '../ipc/decoder';
import type { MergedProcessRow } from '../ipc/types';
import { TelemetryStore } from '../store/telemetryStore';

/** Slot 9 of the mock is another user's process: named, without readings. */
const WITHHELD_PID = 1036;

function mockStore() {
  const snapshot = decodeSystemSnapshot(readFileSync('src/ipc/__fixtures__/mock-tick1.bin'));
  const store = new TelemetryStore();
  store.ingestSnapshot(snapshot, 0);
  store.ingestSnapshot({ ...snapshot, new_static_procs: [] }, 500);
  return { store, capabilities: snapshot.capabilities };
}

function withheldRow(rows: readonly MergedProcessRow[]) {
  return rows.find((row) => row.pid === WITHHELD_PID)!;
}

function pidsSortedBy(field: SortField, direction: SortDirection, rows: MergedProcessRow[]) {
  const { capabilities } = mockStore();
  const { unmount } = render(
    <ProcessTable
      rows={rows}
      capabilities={capabilities}
      selectedKey={null}
      groupByContainer={false}
      sortField={field}
      sortDirection={direction}
      onSortChange={vi.fn()}
      onSelectRow={vi.fn()}
    />,
  );
  const pids = screen
    .getAllByTestId('process-row')
    .map((row) => Number.parseInt(row.textContent ?? '', 10));
  unmount();
  return pids;
}

describe('a process whose readings the OS withholds', () => {
  it('is listed by name with "n/a" for each missing reading', () => {
    const { store, capabilities } = mockStore();
    render(
      <ProcessTable
        rows={[withheldRow(store.getViewState().rows)]}
        capabilities={capabilities}
        selectedKey={null}
        groupByContainer={true}
        sortField="cpu"
        sortDirection="desc"
        onSortChange={vi.fn()}
        onSelectRow={vi.fn()}
      />,
    );

    const row = screen.getByTestId('process-row');
    expect(row).toHaveTextContent('mock-updater-009');
    expect(row.textContent?.match(/n\/a/g)).toHaveLength(3);
    expect(row).not.toHaveTextContent('%');
    // Its group has nothing to add up either.
    expect(screen.getByText(/\(1\)/).parentElement).toHaveTextContent('n/a');
  });

  it('sorts last by a reading it does not have, in both directions', () => {
    const rows = mockStore().store.getViewState().rows.slice(7, 12);
    for (const field of ['cpu', 'ram', 'disk'] as const) {
      expect(pidsSortedBy(field, 'desc', rows).at(-1)).toBe(WITHHELD_PID);
      expect(pidsSortedBy(field, 'asc', rows).at(-1)).toBe(WITHHELD_PID);
    }
    expect(pidsSortedBy('pid', 'asc', rows)[2]).toBe(WITHHELD_PID);
  });

  it('has no CPU history, live or in the past', () => {
    const { store } = mockStore();
    expect(withheldRow(store.getViewState().rows).cpuHistory).toEqual([]);
    store.scrubToSeconds(-1);
    expect(store.getViewState().isScrubbing).toBe(true);
    expect(withheldRow(store.getViewState().rows).cpuHistory).toEqual([]);
  });

  it('shows "n/a" in the inspector, the cards and the mobile sheet', () => {
    const row = withheldRow(mockStore().store.getViewState().rows);
    const panel = {
      row,
      hasPerPidNet: true,
      details: { status: 'loading' } as const,
      onAction: vi.fn(),
      onClose: vi.fn(),
    };
    const views = [
      <InspectorDrawer {...panel} />,
      <MobileTelemetrySheet {...panel} />,
      <ProcessCards rows={[row]} onAction={vi.fn()} onSelectCard={vi.fn()} />,
    ];
    for (const view of views) {
      const { container, unmount } = render(view);
      expect(container).toHaveTextContent('n/a');
      expect(container).not.toHaveTextContent('0 B /');
      expect(container).not.toHaveTextContent('0.0%');
      expect(container.querySelector('canvas')).toBeNull();
      unmount();
    }
  });
});
