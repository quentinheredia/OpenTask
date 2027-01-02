import type { PrivilegeMode, ProcessActionCommand, ProcessActionError } from '../ipc/types';

export const PRIVILEGE_LABELS: Record<PrivilegeMode, string> = {
  StandardUser: 'Standard',
  ElevatedAdminOrRoot: 'Elevated',
  AndroidSandboxed: 'Android Sandboxed',
  AndroidShizukuOrAdb: 'Android Shizuku/ADB',
};

export function isAndroid(mode: PrivilegeMode | undefined): boolean {
  return mode === 'AndroidSandboxed' || mode === 'AndroidShizukuOrAdb';
}

const REFUSAL_HINTS: Record<PrivilegeMode, string> = {
  StandardUser:
    'It belongs to another user or the system. Run sysmon as administrator or root to control it.',
  ElevatedAdminOrRoot: 'The system protects this process, even from administrators.',
  AndroidSandboxed: 'Controlling other apps needs the privileged helper (Shizuku or ADB).',
  AndroidShizukuOrAdb: 'The system protects this process from the ADB shell user.',
};

function actionVerb(action: ProcessActionCommand): string {
  switch (action) {
    case 'suspend':
      return 'freeze';
    case 'resume':
      return 'thaw';
    case 'terminate':
    case 'kill':
      return action;
    default:
      return 'change the priority of';
  }
}

export function describeActionFailure(
  action: ProcessActionCommand,
  target: string,
  error: unknown,
  mode: PrivilegeMode,
): string {
  const { kind, message } = toActionError(error);
  const attempt = `Could not ${actionVerb(action)} ${target}`;
  switch (kind) {
    case 'PermissionDenied':
      return `${attempt}: permission denied. ${REFUSAL_HINTS[mode]}`;
    case 'ProcessReplaced':
      return `${attempt}: it has exited, and another process now has its PID.`;
    default:
      return `${attempt}: ${message}`;
  }
}

function toActionError(error: unknown): ProcessActionError {
  if (typeof error === 'object' && error !== null && 'kind' in error && 'message' in error) {
    return error as ProcessActionError;
  }
  return { kind: 'Failed', message: error instanceof Error ? error.message : String(error) };
}

type DesktopOs = 'Windows' | 'macOS' | 'Linux';

function desktopOs(): DesktopOs {
  const { userAgent } = navigator;
  if (userAgent.includes('Windows')) {
    return 'Windows';
  }
  return userAgent.includes('Mac') ? 'macOS' : 'Linux';
}

const NETWORK_HINTS: Record<DesktopOs, string> = {
  Windows: 'Run sysmon as administrator to measure network per process.',
  macOS: 'sysmon cannot measure network per process on macOS yet.',
  Linux: 'Network per process needs the eBPF rights from sysmon-privileges.',
};

/** Why there is no network reading, and what would change that. */
export function networkAccessHint(): string {
  return NETWORK_HINTS[desktopOs()];
}

const ELEVATION_HINTS: Record<DesktopOs, string> = {
  Windows:
    'Close sysmon and choose Run as administrator to measure network per process and control other users’ processes.',
  macOS:
    'Readings and control cover your own processes. For more, run the terminal dashboard, sysmon-tui, with sudo.',
  Linux:
    'With the .deb installed, run pkexec /usr/libexec/sysmon/sysmon-privileges grant, then restart sysmon. Read the Linux README first: it says what you give away.',
};

export function elevationHint(): string {
  return ELEVATION_HINTS[desktopOs()];
}
