import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { decodeStaticCatalog, decodeSystemSnapshot, makeProcessKeyString } from '../ipc/decoder';
import { TelemetryStore } from '../store/telemetryStore';
import { encodeTestSnapshot } from './testHelpers';

describe('decodeSystemSnapshot & TelemetryStore', () => {
  it('decodes the Rust-generated mock-tick1.bin golden fixture accurately', () => {
    const raw = readFileSync('src/ipc/__fixtures__/mock-tick1.bin');
    const snapshot = decodeSystemSnapshot(raw);

    expect(snapshot.processes).toHaveLength(800);
    expect(snapshot.new_static_procs).toHaveLength(800);
    expect(snapshot.dead_keys).toHaveLength(0);
    expect(snapshot.capabilities.has_system_cpu).toBe(true);
    expect(snapshot.capabilities.privilege_mode).toBe('StandardUser');

    const slot0 = snapshot.processes[0];
    expect(slot0.key.pid).toBe(1000);
    expect(slot0.key.startTimeTicks).toBe(7n);
    const expectedSlot0Cpu = 0.05 + 0.2 * (0.5 + 0.5 * Math.sin((Math.PI * 2) / 40));
    expect(slot0.cpu_usage_percent).toBeCloseTo(expectedSlot0Cpu, 5);

    const slot3 = snapshot.processes[3];
    expect(slot3.key.pid).toBe(1012);
    expect(slot3.cpu_usage_percent).toBeCloseTo(95.0, 4);
    expect(snapshot.new_static_procs[3].name).toBe('mock-database-003');
    expect(snapshot.new_static_procs[3].user).toBe('mock-root');
    expect(snapshot.new_static_procs[3].group_or_container).toBeNull();
  });

  it('preserves row object references on delta ticks and evicts dead keys', () => {
    const frame1 = encodeTestSnapshot({
      processCount: 800,
      slot0Cpu: 12.25,
      includeStatic: true,
    });
    const decoded1 = decodeSystemSnapshot(frame1);
    expect(decoded1.processes).toHaveLength(800);
    expect(decoded1.new_static_procs).toHaveLength(800);
    expect(decoded1.processes[0].cpu_usage_percent).toBeCloseTo(12.25, 4);
    expect(decoded1.system.temp_celsius).toBeCloseTo(55.5, 4);

    const store = new TelemetryStore();
    store.ingestSnapshot(decoded1, 1000);
    const key0 = makeProcessKeyString(1000, 10000n);
    const row0Tick1 = store.getRowByKey(key0);
    expect(row0Tick1?.name).toBe('mock-worker-0');
    expect(store.staticCache.size).toBe(800);

    const frame2 = encodeTestSnapshot({
      processCount: 800,
      slot0Cpu: 95.0,
      includeStatic: false,
      deadKeys: [{ pid: 1004, ticks: 10001n }],
    });
    const decoded2 = decodeSystemSnapshot(frame2);
    store.ingestSnapshot(decoded2, 1500);

    expect(store.getRowByKey(key0)).toBe(row0Tick1);
    expect(row0Tick1?.cpuUsagePercent).toBeCloseTo(95.0, 4);
    expect(store.staticCache.has(makeProcessKeyString(1004, 10001n))).toBe(false);
  });

  it('decodes and merges 800-row delta frames well below frame budget', () => {
    const initialFrame = encodeTestSnapshot({
      processCount: 800,
      slot0Cpu: 10,
      includeStatic: true,
    });
    const deltaFrame = encodeTestSnapshot({
      processCount: 800,
      slot0Cpu: 45,
      includeStatic: false,
    });

    const store = new TelemetryStore();
    store.ingestSnapshot(decodeSystemSnapshot(initialFrame), 0);

    const iterations = 100;
    const t0 = performance.now();
    for (let i = 0; i < iterations; i += 1) {
      store.ingestSnapshot(decodeSystemSnapshot(deltaFrame), (i + 1) * 250);
    }
    const elapsedMs = performance.now() - t0;
    const perFrameMs = elapsedMs / iterations;
    console.info(`[BENCHMARK] 800-row decode + O(N) merge: ${perFrameMs.toFixed(3)} ms/frame`);
    expect(perFrameMs).toBeLessThan(16.6);
  });

  it('decodes empty static catalog cleanly', () => {
    const zeroCount = new Uint8Array(8);
    expect(decodeStaticCatalog(zeroCount)).toEqual([]);
  });
});

