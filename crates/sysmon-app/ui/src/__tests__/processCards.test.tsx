import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ProcessCards } from '../components/ProcessCards';
import type { MergedProcessRow } from '../ipc/types';

const SAMPLE_ROWS: MergedProcessRow[] = [
  {
    keyString: '1000-1',
    pid: 1000,
    startTimeTicks: 1n,
    parentPid: 1,
    name: 'mock-api-0',
    exePath: '/usr/bin/mock-api',
    cmdline: 'mock-api',
    user: 'sysmon',
    groupOrContainer: 'mock/api.service',
    cpuUsagePercent: 42.5,
    rssBytes: 64 * 1024 * 1024,
    virtualBytes: 128 * 1024 * 1024,
    diskReadBps: 0,
    diskWriteBps: 0,
    netRxBps: 0,
    netTxBps: 0,
    threadCount: 4,
    stateCode: 83,
    stateChar: 'S',
    cpuHistory: [42.5],
  },
];

describe('ProcessCards mobile swipe gestures', () => {
  it('calls suspend on swipe left past threshold and requires confirmation before calling kill on swipe right', () => {
    const onAction = vi.fn();
    const onSelectCard = vi.fn();

    render(
      <ProcessCards rows={SAMPLE_ROWS} onAction={onAction} onSelectCard={onSelectCard} />,
    );

    const card = screen.getByTestId('process-card-1000');

    // Swipe left past threshold (-110px) -> immediate suspend
    fireEvent.pointerDown(card, { pointerId: 1, clientX: 200 });
    fireEvent.pointerMove(card, { pointerId: 1, clientX: 90 });
    fireEvent.pointerUp(card, { pointerId: 1, clientX: 90 });

    expect(onAction).toHaveBeenCalledTimes(1);
    expect(onAction).toHaveBeenCalledWith(SAMPLE_ROWS[0], 'suspend');

    onAction.mockClear();

    // Swipe right past threshold (+110px) -> opens confirmation, does not kill immediately
    fireEvent.pointerDown(card, { pointerId: 2, clientX: 100 });
    fireEvent.pointerMove(card, { pointerId: 2, clientX: 210 });
    fireEvent.pointerUp(card, { pointerId: 2, clientX: 210 });

    expect(onAction).not.toHaveBeenCalled();

    const confirmBtn = screen.getByRole('button', { name: /Confirm Kill/i });
    fireEvent.click(confirmBtn);
    expect(onAction).toHaveBeenCalledTimes(1);
    expect(onAction).toHaveBeenCalledWith(SAMPLE_ROWS[0], 'kill');
  });
});

