import { fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { TimeTravelScrubber } from '../components/TimeTravelScrubber';
import { decodeSystemSnapshot } from '../ipc/decoder';
import type { DecodedSystemSnapshot } from '../ipc/types';
import { TelemetryStore } from '../store/telemetryStore';
import { encodeTestSnapshot } from './testHelpers';

function makeFrame(index: number): DecodedSystemSnapshot {
  return {
    capabilities: {
      can_read_all_processes: true,
      has_per_pid_network: false,
      has_socket_table: false,
      can_suspend_resume: true,
      has_system_cpu: true,
      privilege_mode: 'StandardUser',
    },
    system: {
      uptime_secs: 1000 + index,
      cpu_total_percent: index,
      cpu_per_core_percent: [index],
      mem_total_bytes: 1024,
      mem_used_bytes: 512,
      mem_available_bytes: 512,
      swap_total_bytes: 0,
      swap_used_bytes: 0,
      temp_celsius: 50,
    },
    processes: [
      {
        key: { pid: 1000, startTimeTicks: 1n },
        keyString: '1000-1',
        cpu_usage_percent: index,
        rss_bytes: 1024 * 1024,
        virtual_bytes: 2048 * 1024,
        disk_read_bps: 0,
        disk_write_bps: 0,
        net_rx_bps: 0,
        net_tx_bps: 0,
        thread_count: 1,
        state_code: 83,
        state: 'S',
      },
    ],
    new_static_procs:
      index === 0
        ? [
            {
              key: { pid: 1000, startTimeTicks: 1n },
              keyString: '1000-1',
              parent_pid: 1,
              name: 'mock-probe-0',
              exe_path: '/bin/mock-probe',
              cmdline: 'mock-probe',
              user: 'sysmon',
              group_or_container: 'mock/core',
            },
          ]
        : [],
    dead_keys: [],
  };
}

function ScrubberHarness({ store }: { store: TelemetryStore }) {
  const [view, setView] = useState(() => store.getViewState());

  return (
    <div>
      <div data-testid="shown-cpu">{view.rows[0]?.cpuUsagePercent ?? -1}</div>
      <div data-testid="shown-seq">{view.inspectedFrameSeq}</div>
      <TimeTravelScrubber
        isScrubbing={view.isScrubbing}
        scrubSeconds={view.scrubSeconds}
        ringLength={view.ringLength}
        inspectedFrameSeq={view.inspectedFrameSeq}
        onScrub={(secs) => {
          store.scrubToSeconds(secs);
          setView(store.getViewState());
        }}
        onReturnLive={() => {
          store.returnToLive();
          setView(store.getViewState());
        }}
      />
      <button
        type="button"
        onClick={() => {
          store.ingestSnapshot(makeFrame(130));
          setView(store.getViewState());
        }}
      >
        Push Live Frame 130
      </button>
    </div>
  );
}

describe('TimeTravelScrubber', () => {
  it('shows frame 10 after 130 frames when scrubbed to -60s and holds steady while live frames arrive', () => {
    const store = new TelemetryStore();
    for (let i = 0; i < 130; i += 1) {
      store.ingestSnapshot(makeFrame(i), i * 500);
    }

    render(<ScrubberHarness store={store} />);
    expect(screen.getByTestId('shown-cpu')).toHaveTextContent('129');

    const slider = screen.getByRole('slider', { name: /Time-travel scrubber/i });
    fireEvent.change(slider, { target: { value: '-60' } });

    expect(screen.getByTestId('shown-cpu')).toHaveTextContent('10');
    expect(screen.getByTestId('shown-seq')).toHaveTextContent('10');

    fireEvent.click(screen.getByRole('button', { name: /Push Live Frame 130/i }));
    expect(screen.getByTestId('shown-cpu')).toHaveTextContent('10');
    expect(screen.getByTestId('shown-seq')).toHaveTextContent('10');

    fireEvent.click(screen.getByRole('button', { name: 'Live' }));
    expect(screen.getByTestId('shown-cpu')).toHaveTextContent('130');
  });

  it('goes back no further than the frames it holds', () => {
    const store = new TelemetryStore();
    for (let i = 0; i <= 10; i += 1) {
      store.ingestSnapshot(makeFrame(i), i * 500);
    }

    store.scrubToSeconds(-2);
    expect(store.getViewState().inspectedFrameSeq).toBe(6);

    store.scrubToSeconds(-60);
    expect(store.getViewState().inspectedFrameSeq).toBe(0);
    expect(store.getViewState().scrubSeconds).toBe(-5);
  });

  it('scrubs across 120 frames of 800 rows well within a 60fps frame budget (< 16.6 ms)', () => {
    const store = new TelemetryStore();
    const initial = decodeSystemSnapshot(
      encodeTestSnapshot({ processCount: 800, slot0Cpu: 1, includeStatic: true }),
    );
    store.ingestSnapshot(initial, 0);

    const delta = decodeSystemSnapshot(
      encodeTestSnapshot({ processCount: 800, slot0Cpu: 50, includeStatic: false }),
    );
    for (let i = 1; i < 120; i += 1) {
      store.ingestSnapshot(delta, i * 500);
    }

    const t0 = performance.now();
    for (let sec = -60; sec < 0; sec += 1) {
      store.scrubToSeconds(sec);
      store.getViewState();
    }
    const elapsedMs = performance.now() - t0;
    const perScrubMs = elapsedMs / 60;
    console.info(`[BENCHMARK] 800-row scrubber lookup+materialize: ${perScrubMs.toFixed(3)} ms/scrub`);
    expect(perScrubMs).toBeLessThan(16.6);
  });
});
