import { makeProcessKeyString } from '../ipc/decoder';
import { isMeasured } from '../utils/format';
import type {
  DecodedSystemSnapshot,
  HistoryPayload,
  MergedProcessRow,
  ProcessDelta,
  StaticProcessInfo,
  SystemMetrics,
  TelemetryCapabilities,
} from '../ipc/types';

export const HISTORY_RING_CAPACITY = 120;
const PROCESS_SPARKLINE_LEN = 30;
const MAX_SCRUB_SECONDS = 60;

export interface CompactProcessSample {
  keyString: string;
  pid: number;
  startTimeTicks: bigint;
  cpuUsagePercent: number;
  rssBytes: number;
  virtualBytes: number;
  diskReadBps: number;
  diskWriteBps: number;
  netRxBps: number;
  netTxBps: number;
  threadCount: number;
  stateCode: number;
  stateChar: string;
}

/** The system-wide readings of one frame, which the charts and exports are made of. */
export interface FramePoint {
  seq: number;
  timestampMs: number;
  /** `null` when the probe does not measure system CPU. */
  cpuPercent: number | null;
  corePercents: readonly number[];
  memUsedBytes: number;
  memPercent: number;
  /** Sums over the processes whose readings are not withheld. */
  diskReadBps: number;
  diskWriteBps: number;
  /** Sums over all processes, or `null` when nothing measures network per process. */
  netRxBps: number | null;
  netTxBps: number | null;
}

export interface RingFrame {
  frameSeq: number;
  timestampMs: number;
  point: FramePoint;
  capabilities: TelemetryCapabilities;
  system: SystemMetrics;
  processes: CompactProcessSample[];
}

export interface TelemetryViewState {
  capabilities: TelemetryCapabilities | null;
  system: SystemMetrics | null;
  rows: MergedProcessRow[];
  cpuHistory: readonly number[];
  memHistory: readonly number[];
  frameCount: number;
  ringLength: number;
  isScrubbing: boolean;
  scrubSeconds: number;
  inspectedFrameSeq: number | null;
  /** How many frames the shown one is behind the newest. */
  framesBehind: number;
  /** Every frame held, oldest first. */
  points: readonly FramePoint[];
  /** The frame shown: the newest, or the one scrubbed to. */
  current: FramePoint | null;
  /** The measured time between frames. */
  stepMs: number | null;
  cachedPids: number;
}

const DEFAULT_STATIC_PLACEHOLDER = {
  parent_pid: 0,
  exe_path: '',
  cmdline: '',
  user: 'unknown',
  group_or_container: null,
};

export class TelemetryStore {
  readonly staticCache = new Map<string, StaticProcessInfo>();
  private readonly retiredStaticCache = new Map<string, StaticProcessInfo>();
  private readonly rowsByKey = new Map<string, MergedProcessRow>();
  private liveRows: MergedProcessRow[] = [];

  private readonly frameRing: RingFrame[] = [];
  // Replaced, not mutated, on every sample: the sparklines redraw when the array changes.
  private cpuHistory: readonly number[] = [];
  private memHistory: readonly number[] = [];
  private points: readonly FramePoint[] = [];

  private latestCapabilities: TelemetryCapabilities | null = null;
  private latestSystem: SystemMetrics | null = null;
  private frameCounter = 0;

  private scrubSecondsValue: number | null = null;
  private frozenFrame: RingFrame | null = null;
  private frozenRows: MergedProcessRow[] = [];

  seedStaticCatalog(items: readonly StaticProcessInfo[]): void {
    for (let i = 0; i < items.length; i += 1) {
      const info = items[i];
      this.staticCache.set(info.keyString, info);
      const existingRow = this.rowsByKey.get(info.keyString);
      if (existingRow) {
        this.applyStaticToRow(existingRow, info);
      }
    }
  }

  seedHistory(history: HistoryPayload): void {
    if (history.cpu_total_percent.length > 0) {
      this.cpuHistory = history.cpu_total_percent.slice(-HISTORY_RING_CAPACITY);
    }
    if (history.mem_used_percent.length > 0) {
      this.memHistory = history.mem_used_percent.slice(-HISTORY_RING_CAPACITY);
    }
    if (history.top_processes) {
      for (let i = 0; i < history.top_processes.length; i += 1) {
        const proc = history.top_processes[i];
        const keyStr = makeProcessKeyString(proc.key.pid, proc.key.start_time_ticks);
        const existingRow = this.rowsByKey.get(keyStr);
        if (existingRow && proc.cpu_percent.length > 0) {
          existingRow.cpuHistory = proc.cpu_percent.slice(-PROCESS_SPARKLINE_LEN);
        }
      }
    }
  }

  ingestSnapshot(snapshot: DecodedSystemSnapshot, timestampMs = Date.now()): void {
    // 1. Evict dead keys from static cache and active row map.
    for (let i = 0; i < snapshot.dead_keys.length; i += 1) {
      const dead = snapshot.dead_keys[i];
      const keyStr = makeProcessKeyString(dead.pid, dead.startTimeTicks);
      const evicted = this.staticCache.get(keyStr);
      if (evicted) {
        this.retiredStaticCache.set(keyStr, evicted);
        if (this.retiredStaticCache.size > 2000) {
          const oldestKey = this.retiredStaticCache.keys().next().value;
          if (oldestKey !== undefined) {
            this.retiredStaticCache.delete(oldestKey);
          }
        }
      }
      this.staticCache.delete(keyStr);
      this.rowsByKey.delete(keyStr);
    }

    // 2. Insert newly discovered static process info.
    for (let i = 0; i < snapshot.new_static_procs.length; i += 1) {
      const info = snapshot.new_static_procs[i];
      this.staticCache.set(info.keyString, info);
      const existingRow = this.rowsByKey.get(info.keyString);
      if (existingRow) {
        this.applyStaticToRow(existingRow, info);
      }
    }

    // 3. Merge ProcessDeltas in O(N) time without allocating new row objects for unchanged processes.
    const nextRows = new Array<MergedProcessRow>(snapshot.processes.length);
    const compactSamples = new Array<CompactProcessSample>(snapshot.processes.length);

    for (let i = 0; i < snapshot.processes.length; i += 1) {
      const delta = snapshot.processes[i];
      const staticInfo = this.staticCache.get(delta.keyString);
      let row = this.rowsByKey.get(delta.keyString);

      if (row === undefined) {
        row = this.createRow(delta, staticInfo);
        this.rowsByKey.set(delta.keyString, row);
      } else {
        this.updateRowInPlace(row, delta, staticInfo);
      }

      nextRows[i] = row;
      compactSamples[i] = {
        keyString: delta.keyString,
        pid: delta.key.pid,
        startTimeTicks: delta.key.startTimeTicks,
        cpuUsagePercent: delta.cpu_usage_percent,
        rssBytes: delta.rss_bytes,
        virtualBytes: delta.virtual_bytes,
        diskReadBps: delta.disk_read_bps,
        diskWriteBps: delta.disk_write_bps,
        netRxBps: delta.net_rx_bps,
        netTxBps: delta.net_tx_bps,
        threadCount: delta.thread_count,
        stateCode: delta.state_code,
        stateChar: delta.state,
      };
    }

    this.liveRows = nextRows;
    this.latestCapabilities = snapshot.capabilities;
    this.latestSystem = snapshot.system;

    // 4. Push into global metric ring histories and 120-frame time-travel ring.
    const memPct =
      snapshot.system.mem_total_bytes > 0
        ? (snapshot.system.mem_used_bytes / snapshot.system.mem_total_bytes) * 100
        : 0;
    if (snapshot.capabilities.has_system_cpu) {
      this.cpuHistory = withSample(this.cpuHistory, snapshot.system.cpu_total_percent);
    }
    this.memHistory = withSample(this.memHistory, memPct);

    const point = summarize(snapshot, this.frameCounter, timestampMs, memPct);
    this.points = [...this.points.slice(1 - HISTORY_RING_CAPACITY), point];
    const frame: RingFrame = {
      frameSeq: this.frameCounter,
      timestampMs,
      point,
      capabilities: snapshot.capabilities,
      system: snapshot.system,
      processes: compactSamples,
    };
    this.frameCounter += 1;

    this.frameRing.push(frame);
    if (this.frameRing.length > HISTORY_RING_CAPACITY) {
      this.frameRing.shift();
    }
  }

  scrubToSeconds(seconds: number): void {
    if (this.frameRing.length === 0) {
      this.returnToLive();
      return;
    }
    const newestMs = this.frameRing[this.frameRing.length - 1].timestampMs;
    const heldSeconds = Math.ceil((newestMs - this.frameRing[0].timestampMs) / 1000);
    const clamped = Math.max(-MAX_SCRUB_SECONDS, -heldSeconds, seconds);
    if (clamped >= 0) {
      this.returnToLive();
      return;
    }

    this.freeze(this.frameNearest(newestMs + clamped * 1000), clamped);
  }

  /** Holds the newest frame on screen while new ones keep arriving behind it. */
  pause(): void {
    this.scrubToFramesBehind(0);
  }

  /** Holds the frame this many frames before the newest, or the oldest one held. */
  scrubToFramesBehind(framesBehind: number): void {
    const newest = this.frameRing[this.frameRing.length - 1];
    if (newest === undefined) {
      return;
    }
    const index = this.frameRing.length - 1 - Math.max(0, framesBehind);
    const target = this.frameRing[Math.max(0, index)];
    const seconds = Math.round((newest.timestampMs - target.timestampMs) / 1000);
    this.freeze(target, seconds > 0 ? -seconds : 0);
  }

  /** Moves the held frame by `delta` frames. Stays paused at either end. */
  stepFrames(delta: number): void {
    this.scrubToFramesBehind(this.framesBehind() - delta);
  }

  private freeze(frame: RingFrame, scrubSeconds: number): void {
    this.scrubSecondsValue = scrubSeconds;
    this.frozenFrame = frame;
    this.frozenRows = this.materializeFrameRows(frame);
  }

  private framesBehind(): number {
    return this.frozenFrame === null ? 0 : this.frameCounter - 1 - this.frozenFrame.frameSeq;
  }

  private frameNearest(timestampMs: number): RingFrame {
    const distance = (frame: RingFrame) => Math.abs(frame.timestampMs - timestampMs);
    return this.frameRing.reduce((best, frame) =>
      distance(frame) < distance(best) ? frame : best,
    );
  }

  returnToLive(): void {
    this.scrubSecondsValue = null;
    this.frozenFrame = null;
    this.frozenRows = [];
  }

  getRowByKey(keyString: string): MergedProcessRow | undefined {
    if (this.frozenFrame !== null) {
      return this.frozenRows.find((r) => r.keyString === keyString);
    }
    return this.rowsByKey.get(keyString);
  }

  getViewState(): TelemetryViewState {
    if (this.frozenFrame !== null && this.scrubSecondsValue !== null) {
      return {
        capabilities: this.frozenFrame.capabilities,
        system: this.frozenFrame.system,
        rows: this.frozenRows,
        cpuHistory: this.cpuHistory,
        memHistory: this.memHistory,
        frameCount: this.frameCounter,
        ringLength: this.frameRing.length,
        isScrubbing: true,
        scrubSeconds: this.scrubSecondsValue,
        inspectedFrameSeq: this.frozenFrame.frameSeq,
        framesBehind: this.framesBehind(),
        points: this.points,
        current: this.frozenFrame.point,
        stepMs: medianStepMs(this.points),
        cachedPids: this.staticCache.size,
      };
    }

    return {
      capabilities: this.latestCapabilities,
      system: this.latestSystem,
      rows: this.liveRows,
      cpuHistory: this.cpuHistory,
      memHistory: this.memHistory,
      frameCount: this.frameCounter,
      ringLength: this.frameRing.length,
      isScrubbing: false,
      scrubSeconds: 0,
      inspectedFrameSeq: this.frameCounter > 0 ? this.frameCounter - 1 : null,
      framesBehind: 0,
      points: this.points,
      current: this.points[this.points.length - 1] ?? null,
      stepMs: medianStepMs(this.points),
      cachedPids: this.staticCache.size,
    };
  }

  private createRow(delta: ProcessDelta, staticInfo: StaticProcessInfo | undefined): MergedProcessRow {
    return {
      keyString: delta.keyString,
      pid: delta.key.pid,
      startTimeTicks: delta.key.startTimeTicks,
      parentPid: staticInfo?.parent_pid ?? DEFAULT_STATIC_PLACEHOLDER.parent_pid,
      name: displayName(staticInfo, delta.key.pid),
      exePath: staticInfo?.exe_path ?? DEFAULT_STATIC_PLACEHOLDER.exe_path,
      cmdline: staticInfo?.cmdline ?? DEFAULT_STATIC_PLACEHOLDER.cmdline,
      user: staticInfo?.user ?? DEFAULT_STATIC_PLACEHOLDER.user,
      groupOrContainer: staticInfo?.group_or_container ?? DEFAULT_STATIC_PLACEHOLDER.group_or_container,
      cpuUsagePercent: delta.cpu_usage_percent,
      rssBytes: delta.rss_bytes,
      virtualBytes: delta.virtual_bytes,
      diskReadBps: delta.disk_read_bps,
      diskWriteBps: delta.disk_write_bps,
      netRxBps: delta.net_rx_bps,
      netTxBps: delta.net_tx_bps,
      threadCount: delta.thread_count,
      stateCode: delta.state_code,
      stateChar: delta.state,
      cpuHistory: isMeasured(delta.state) ? [delta.cpu_usage_percent] : [],
    };
  }

  private updateRowInPlace(
    row: MergedProcessRow,
    delta: ProcessDelta,
    staticInfo: StaticProcessInfo | undefined,
  ): void {
    row.cpuUsagePercent = delta.cpu_usage_percent;
    row.rssBytes = delta.rss_bytes;
    row.virtualBytes = delta.virtual_bytes;
    row.diskReadBps = delta.disk_read_bps;
    row.diskWriteBps = delta.disk_write_bps;
    row.netRxBps = delta.net_rx_bps;
    row.netTxBps = delta.net_tx_bps;
    row.threadCount = delta.thread_count;
    row.stateCode = delta.state_code;
    row.stateChar = delta.state;

    if (isMeasured(delta.state)) {
      row.cpuHistory.push(delta.cpu_usage_percent);
      if (row.cpuHistory.length > PROCESS_SPARKLINE_LEN) {
        row.cpuHistory.shift();
      }
    } else {
      row.cpuHistory = [];
    }

    if (staticInfo !== undefined && row.exePath !== staticInfo.exe_path) {
      this.applyStaticToRow(row, staticInfo);
    }
  }

  private applyStaticToRow(row: MergedProcessRow, info: StaticProcessInfo): void {
    row.parentPid = info.parent_pid;
    row.name = displayName(info, info.key.pid);
    row.exePath = info.exe_path;
    row.cmdline = info.cmdline;
    row.user = info.user;
    row.groupOrContainer = info.group_or_container;
  }

  private materializeFrameRows(frame: RingFrame): MergedProcessRow[] {
    const out = new Array<MergedProcessRow>(frame.processes.length);
    for (let i = 0; i < frame.processes.length; i += 1) {
      const sample = frame.processes[i];
      const staticInfo =
        this.staticCache.get(sample.keyString) ?? this.retiredStaticCache.get(sample.keyString);
      out[i] = {
        keyString: sample.keyString,
        pid: sample.pid,
        startTimeTicks: sample.startTimeTicks,
        parentPid: staticInfo?.parent_pid ?? 0,
        name: displayName(staticInfo, sample.pid),
        exePath: staticInfo?.exe_path ?? '',
        cmdline: staticInfo?.cmdline ?? '',
        user: staticInfo?.user ?? 'unknown',
        groupOrContainer: staticInfo?.group_or_container ?? null,
        cpuUsagePercent: sample.cpuUsagePercent,
        rssBytes: sample.rssBytes,
        virtualBytes: sample.virtualBytes,
        diskReadBps: sample.diskReadBps,
        diskWriteBps: sample.diskWriteBps,
        netRxBps: sample.netRxBps,
        netTxBps: sample.netTxBps,
        threadCount: sample.threadCount,
        stateCode: sample.stateCode,
        stateChar: sample.stateChar,
        cpuHistory: isMeasured(sample.stateChar) ? [sample.cpuUsagePercent] : [],
      };
    }
    return out;
  }
}

function summarize(
  snapshot: DecodedSystemSnapshot,
  seq: number,
  timestampMs: number,
  memPercent: number,
): FramePoint {
  const { capabilities, system, processes } = snapshot;
  let diskReadBps = 0;
  let diskWriteBps = 0;
  let netRxBps = 0;
  let netTxBps = 0;
  for (let i = 0; i < processes.length; i += 1) {
    diskReadBps += processes[i].disk_read_bps;
    diskWriteBps += processes[i].disk_write_bps;
    netRxBps += processes[i].net_rx_bps;
    netTxBps += processes[i].net_tx_bps;
  }
  const hasNet = capabilities.has_per_pid_network;
  return {
    seq,
    timestampMs,
    cpuPercent: capabilities.has_system_cpu ? system.cpu_total_percent : null,
    corePercents: system.cpu_per_core_percent,
    memUsedBytes: system.mem_used_bytes,
    memPercent,
    diskReadBps,
    diskWriteBps,
    netRxBps: hasNet ? netRxBps : null,
    netTxBps: hasNet ? netTxBps : null,
  };
}

const STEP_SAMPLES = 9;
const STEP_ROUNDING_MS = 50;

/** Frames arrive with some jitter, so this is rounded to what the collector was set to. */
function medianStepMs(points: readonly FramePoint[]): number | null {
  const recent = points.slice(-STEP_SAMPLES);
  const gaps = recent.slice(1).map((point, i) => point.timestampMs - recent[i].timestampMs);
  if (gaps.length === 0) {
    return null;
  }
  const median = gaps.sort((a, b) => a - b)[Math.floor(gaps.length / 2)];
  return Math.max(STEP_ROUNDING_MS, Math.round(median / STEP_ROUNDING_MS) * STEP_ROUNDING_MS);
}

function withSample(ring: readonly number[], value: number): readonly number[] {
  return [...ring.slice(1 - HISTORY_RING_CAPACITY), value];
}

/** A process may have an empty name, or none yet: static info can lag a frame. */
function displayName(info: StaticProcessInfo | undefined, pid: number): string {
  return info?.name || `pid-${pid}`;
}
