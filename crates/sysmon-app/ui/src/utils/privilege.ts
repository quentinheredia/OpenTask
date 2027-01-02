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
