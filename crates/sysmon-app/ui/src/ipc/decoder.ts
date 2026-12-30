import type {
  DecodedSystemSnapshot,
  PrivilegeMode,
  ProcessDelta,
  ProcessKey,
  StaticProcessInfo,
  SystemMetrics,
  TelemetryCapabilities,
} from './types';

const PRIVILEGE_MODES: readonly PrivilegeMode[] = [
  'StandardUser',
  'ElevatedAdminOrRoot',
  'AndroidSandboxed',
  'AndroidShizukuOrAdb',
];

const TEXT_DECODER = new TextDecoder('utf-8');
const U64_MAX_SAFE = BigInt(Number.MAX_SAFE_INTEGER);

export function makeProcessKeyString(pid: number, startTimeTicks: bigint | string): string {
  return `${pid}-${startTimeTicks.toString()}`;
}

class BincodeReader {
  private readonly view: DataView;
  private readonly bytes: Uint8Array;
  private offset = 0;

  constructor(buffer: ArrayBuffer | ArrayBufferView) {
    if (ArrayBuffer.isView(buffer)) {
      this.bytes = new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
      this.view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
    } else {
      this.bytes = new Uint8Array(buffer);
      this.view = new DataView(buffer);
    }
  }

  private ensure(byteCount: number): void {
    if (this.offset + byteCount > this.bytes.byteLength) {
      throw new RangeError(
        `Unexpected end of bincode stream at offset ${this.offset} (need ${byteCount} bytes, have ${this.bytes.byteLength - this.offset})`,
      );
    }
  }

  readU8(): number {
    this.ensure(1);
    const value = this.view.getUint8(this.offset);
    this.offset += 1;
    return value;
  }

  readBool(): boolean {
    return this.readU8() !== 0;
  }

  readU32(): number {
    this.ensure(4);
    const value = this.view.getUint32(this.offset, true);
    this.offset += 4;
    return value;
  }

  readF32(): number {
    this.ensure(4);
    const value = this.view.getFloat32(this.offset, true);
    this.offset += 4;
    return value;
  }

  readU64BigInt(): bigint {
    this.ensure(8);
    const value = this.view.getBigUint64(this.offset, true);
    this.offset += 8;
    return value;
  }

  readU64Number(): number {
    const big = this.readU64BigInt();
    return big <= U64_MAX_SAFE ? Number(big) : Number(big);
  }

  readString(): string {
    const byteLen = this.readU64Number();
    this.ensure(byteLen);
    const slice = this.bytes.subarray(this.offset, this.offset + byteLen);
    this.offset += byteLen;
    return TEXT_DECODER.decode(slice);
  }

  readOptionString(): string | null {
    const tag = this.readU8();
    if (tag === 0) {
      return null;
    }
    if (tag === 1) {
      return this.readString();
    }
    throw new Error(`Invalid Option<String> tag: ${tag}`);
  }

  readOptionF32(): number | null {
    const tag = this.readU8();
    if (tag === 0) {
      return null;
    }
    if (tag === 1) {
      return this.readF32();
    }
    throw new Error(`Invalid Option<f32> tag: ${tag}`);
  }

  readProcessKey(): ProcessKey {
    const pid = this.readU32();
    const startTimeTicks = this.readU64BigInt();
    return { pid, startTimeTicks };
  }
}

function decodeCapabilities(reader: BincodeReader): TelemetryCapabilities {
  const can_read_all_processes = reader.readBool();
  const has_per_pid_network = reader.readBool();
  const has_socket_table = reader.readBool();
  const can_suspend_resume = reader.readBool();
  const has_system_cpu = reader.readBool();
  const modeIndex = reader.readU32();
  const privilege_mode = PRIVILEGE_MODES[modeIndex];
  if (!privilege_mode) {
    throw new Error(`Unknown PrivilegeMode discriminant: ${modeIndex}`);
  }
  return {
    can_read_all_processes,
    has_per_pid_network,
    has_socket_table,
    can_suspend_resume,
    has_system_cpu,
    privilege_mode,
  };
}

function decodeSystemMetrics(reader: BincodeReader): SystemMetrics {
  const uptime_secs = reader.readU64Number();
  const cpu_total_percent = reader.readF32();
  const coreCount = reader.readU64Number();
  const cpu_per_core_percent = new Array<number>(coreCount);
  for (let i = 0; i < coreCount; i += 1) {
    cpu_per_core_percent[i] = reader.readF32();
  }
  const mem_total_bytes = reader.readU64Number();
  const mem_used_bytes = reader.readU64Number();
  const mem_available_bytes = reader.readU64Number();
  const swap_total_bytes = reader.readU64Number();
  const swap_used_bytes = reader.readU64Number();
  const temp_celsius = reader.readOptionF32();

  return {
    uptime_secs,
    cpu_total_percent,
    cpu_per_core_percent,
    mem_total_bytes,
    mem_used_bytes,
    mem_available_bytes,
    swap_total_bytes,
    swap_used_bytes,
    temp_celsius,
  };
}

function decodeProcessDelta(reader: BincodeReader): ProcessDelta {
  const key = reader.readProcessKey();
  const cpu_usage_percent = reader.readF32();
  const rss_bytes = reader.readU64Number();
  const virtual_bytes = reader.readU64Number();
  const disk_read_bps = reader.readU64Number();
  const disk_write_bps = reader.readU64Number();
  const net_rx_bps = reader.readU64Number();
  const net_tx_bps = reader.readU64Number();
  const thread_count = reader.readU32();
  const state_code = reader.readU8();

  return {
    key,
    keyString: makeProcessKeyString(key.pid, key.startTimeTicks),
    cpu_usage_percent,
    rss_bytes,
    virtual_bytes,
    disk_read_bps,
    disk_write_bps,
    net_rx_bps,
    net_tx_bps,
    thread_count,
    state_code,
    state: String.fromCharCode(state_code),
  };
}

function decodeStaticProcessInfo(reader: BincodeReader): StaticProcessInfo {
  const key = reader.readProcessKey();
  const parent_pid = reader.readU32();
  const name = reader.readString();
  const exe_path = reader.readString();
  const cmdline = reader.readString();
  const user = reader.readString();
  const group_or_container = reader.readOptionString();

  return {
    key,
    keyString: makeProcessKeyString(key.pid, key.startTimeTicks),
    parent_pid,
    name,
    exe_path,
    cmdline,
    user,
    group_or_container,
  };
}

/**
 * Decodes a `bincode` 1.3 little-endian `SystemSnapshot` frame using a `DataView`.
 */
export function decodeSystemSnapshot(buffer: ArrayBuffer | ArrayBufferView): DecodedSystemSnapshot {
  const reader = new BincodeReader(buffer);
  const capabilities = decodeCapabilities(reader);
  const system = decodeSystemMetrics(reader);

  const procCount = reader.readU64Number();
  const processes = new Array<ProcessDelta>(procCount);
  for (let i = 0; i < procCount; i += 1) {
    processes[i] = decodeProcessDelta(reader);
  }

  const staticCount = reader.readU64Number();
  const new_static_procs = new Array<StaticProcessInfo>(staticCount);
  for (let i = 0; i < staticCount; i += 1) {
    new_static_procs[i] = decodeStaticProcessInfo(reader);
  }

  const deadCount = reader.readU64Number();
  const dead_keys = new Array<ProcessKey>(deadCount);
  for (let i = 0; i < deadCount; i += 1) {
    dead_keys[i] = reader.readProcessKey();
  }

  return {
    capabilities,
    system,
    processes,
    new_static_procs,
    dead_keys,
  };
}

/**
 * Decodes a `bincode` 1.3 serialized `Vec<Arc<StaticProcessInfo>>` payload from `get_static_catalog`.
 */
export function decodeStaticCatalog(buffer: ArrayBuffer | ArrayBufferView): StaticProcessInfo[] {
  const reader = new BincodeReader(buffer);
  const count = reader.readU64Number();
  const items = new Array<StaticProcessInfo>(count);
  for (let i = 0; i < count; i += 1) {
    items[i] = decodeStaticProcessInfo(reader);
  }
  return items;
}

