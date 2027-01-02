export type PrivilegeMode =
  | 'StandardUser'
  | 'ElevatedAdminOrRoot'
  | 'AndroidSandboxed'
  | 'AndroidShizukuOrAdb';

export interface ProcessKey {
  pid: number;
  startTimeTicks: bigint;
}

export interface TelemetryCapabilities {
  can_read_all_processes: boolean;
  has_per_pid_network: boolean;
  has_socket_table: boolean;
  can_suspend_resume: boolean;
  /** False when the probe cannot read system CPU: its 0 % then means "no reading". */
  has_system_cpu: boolean;
  privilege_mode: PrivilegeMode;
}

export interface StaticProcessInfo {
  key: ProcessKey;
  keyString: string;
  parent_pid: number;
  name: string;
  exe_path: string;
  cmdline: string;
  user: string;
  group_or_container: string | null;
}

export interface ProcessDelta {
  key: ProcessKey;
  keyString: string;
  cpu_usage_percent: number;
  rss_bytes: number;
  virtual_bytes: number;
  disk_read_bps: number;
  disk_write_bps: number;
  net_rx_bps: number;
  net_tx_bps: number;
  thread_count: number;
  state_code: number;
  state: string;
}

export interface SystemMetrics {
  uptime_secs: number;
  cpu_total_percent: number;
  cpu_per_core_percent: number[];
  mem_total_bytes: number;
  mem_used_bytes: number;
  mem_available_bytes: number;
  swap_total_bytes: number;
  swap_used_bytes: number;
  temp_celsius: number | null;
}

export interface DecodedSystemSnapshot {
  capabilities: TelemetryCapabilities;
  system: SystemMetrics;
  processes: ProcessDelta[];
  new_static_procs: StaticProcessInfo[];
  dead_keys: ProcessKey[];
}

export interface ProcessHistoryDto {
  key: {
    pid: number;
    /** A string: a Windows start time exceeds what a JSON number holds exactly. */
    start_time_ticks: string;
  };
  cpu_percent: number[];
  rss_mib: number[];
}

export interface HistoryPayload {
  cpu_total_percent: number[];
  mem_used_percent: number[];
  top_processes?: ProcessHistoryDto[];
}

export type SocketProtocol = 'Tcp' | 'Tcp6' | 'Udp' | 'Udp6';

export type TcpState =
  | 'Listen'
  | 'SynSent'
  | 'SynReceived'
  | 'Established'
  | 'FinWait1'
  | 'FinWait2'
  | 'CloseWait'
  | 'Closing'
  | 'LastAck'
  | 'TimeWait'
  | 'Closed';

export interface SocketInfo {
  protocol: SocketProtocol;
  local_addr: string;
  remote_addr: string | null;
  state: TcpState | null;
}

export interface ThreadInfo {
  tid: number;
  state_code: number;
  cpu_time_ms: number;
}

export interface ProcessDetails {
  /** `null` when the OS will not say, which is not the same as having none. */
  sockets: SocketInfo[] | null;
  threads: ThreadInfo[];
}

/** What `dispatch_process_action` rejects with. */
export interface ProcessActionError {
  kind: 'PermissionDenied' | 'ProcessReplaced' | 'Failed';
  message: string;
}

export type ProcessActionCommand =
  | 'suspend'
  | 'resume'
  | 'terminate'
  | 'kill'
  | `priority:${number}`;

export interface MergedProcessRow {
  keyString: string;
  pid: number;
  startTimeTicks: bigint;
  parentPid: number;
  name: string;
  exePath: string;
  cmdline: string;
  user: string;
  groupOrContainer: string | null;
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
  cpuHistory: number[];
}

/** What Android tells every app about the device. `null` is what it does not report. */
export interface DeviceOverview {
  ram_total_bytes: number;
  ram_available_bytes: number;
  low_memory: boolean;
  storage_total_bytes: number;
  storage_available_bytes: number;
  battery_percent: number | null;
  battery_charging: boolean | null;
  battery_milliamps: number | null;
  battery_celsius: number | null;
  /** `PowerManager.THERMAL_STATUS_*`: 0 (none) to 6 (shutdown). */
  thermal_status: number | null;
  /** 1.0 is where severe throttling starts. */
  thermal_headroom: number | null;
  net_rx_bps: number | null;
  net_tx_bps: number | null;
  cpu_mhz: number[] | null;
}

/** Which surfaces outside the app are switched on. */
export interface Surfaces {
  /** The lock screen card. */
  card: boolean;
  /** The floating overlay. */
  overlay: boolean;
}

export type Surface = keyof Surfaces;
