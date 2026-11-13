const KIB = 1024;
const MIB = KIB * 1024;
const GIB = MIB * 1024;

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 B';
  }
  if (bytes >= GIB) {
    return `${(bytes / GIB).toFixed(2)} GiB`;
  }
  if (bytes >= MIB) {
    return `${(bytes / MIB).toFixed(1)} MiB`;
  }
  if (bytes >= KIB) {
    return `${(bytes / KIB).toFixed(0)} KiB`;
  }
  return `${bytes} B`;
}

export function formatRate(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) {
    return '0 B/s';
  }
  if (bytesPerSec >= GIB) {
    return `${(bytesPerSec / GIB).toFixed(1)} G/s`;
  }
  if (bytesPerSec >= MIB) {
    return `${(bytesPerSec / MIB).toFixed(1)} M/s`;
  }
  if (bytesPerSec >= KIB) {
    return `${(bytesPerSec / KIB).toFixed(0)} K/s`;
  }
  return `${bytesPerSec} B/s`;
}

export function formatUptime(secs: number): string {
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  const rem = Math.floor(secs % 60);
  if (days > 0) {
    return `${days}d ${hours}h ${mins}m`;
  }
  if (hours > 0) {
    return `${hours}h ${mins}m ${rem}s`;
  }
  return `${mins}m ${rem}s`;
}

export function stateLabel(stateChar: string): string {
  switch (stateChar) {
    case 'R':
      return 'RUN';
    case 'S':
      return 'SLP';
    case 'T':
      return 'FRZ';
    case 'Z':
      return 'ZMB';
    default:
      return stateChar || '?';
  }
}

export function cpuSeverityClass(cpuPercent: number): 'crit' | 'warn' | 'normal' {
  if (cpuPercent >= 85) {
    return 'crit';
  }
  if (cpuPercent >= 50) {
    return 'warn';
  }
  return 'normal';
}

