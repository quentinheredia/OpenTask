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
    start_time_ticks: number;
  };
  cpu_percent: number[];
  rss_mib: number[];
}

export interface HistoryPayload {
  cpu_total_percent: number[];
  mem_used_percent: number[];
  top_processes?: ProcessHistoryDto[];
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

