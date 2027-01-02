import { fireEvent, screen } from '@testing-library/react';
export function encodeTestSnapshot(options: {
  processCount: number;
  slot0Cpu: number;
  includeStatic: boolean;
  deadKeys?: Array<{ pid: number; ticks: bigint }>;
  hasSystemCpu?: boolean;
  /** Index into `PrivilegeMode`. */
  privilegeMode?: number;
  /** Overrides every process's name. */
  name?: string;
}): Uint8Array {
  const chunks: number[] = [];
  const pushU8 = (v: number) => chunks.push(v & 0xff);
  const pushU32 = (v: number) => {
    const buf = new ArrayBuffer(4);
    new DataView(buf).setUint32(0, v, true);
    chunks.push(...new Uint8Array(buf));
  };
  const pushF32 = (v: number) => {
    const buf = new ArrayBuffer(4);
    new DataView(buf).setFloat32(0, v, true);
    chunks.push(...new Uint8Array(buf));
  };
  const pushU64 = (v: number | bigint) => {
    const buf = new ArrayBuffer(8);
    new DataView(buf).setBigUint64(0, BigInt(v), true);
    chunks.push(...new Uint8Array(buf));
  };
  const pushString = (s: string) => {
    const encoded = new TextEncoder().encode(s);
    pushU64(encoded.byteLength);
    chunks.push(...encoded);
  };

  pushU8(1);
  pushU8(0);
  pushU8(0);
  pushU8(1);
  const hasSystemCpu = options.hasSystemCpu ?? true;
  pushU8(hasSystemCpu ? 1 : 0);
  pushU32(options.privilegeMode ?? 0);

  pushU64(1200);
  pushF32(hasSystemCpu ? 33.5 : 0);
  const cores = hasSystemCpu ? [25.0, 42.0] : [];
  pushU64(cores.length);
  cores.forEach(pushF32);
  pushU64(16 * 1024 ** 3);
  pushU64(8 * 1024 ** 3);
  pushU64(8 * 1024 ** 3);
  pushU64(4 * 1024 ** 3);
  pushU64(0);
  pushU8(1);
  pushF32(55.5);

  pushU64(options.processCount);
  for (let i = 0; i < options.processCount; i += 1) {
    pushU32(1000 + i * 4);
    pushU64(10000 + i);
    pushF32(i === 0 ? options.slot0Cpu : 1.5);
    pushU64(64 * 1024 * 1024);
    pushU64(256 * 1024 * 1024);
    pushU64(1024);
    pushU64(512);
    pushU64(0);
    pushU64(0);
    pushU32(4);
    pushU8(83);
  }

  if (options.includeStatic) {
    pushU64(options.processCount);
    for (let i = 0; i < options.processCount; i += 1) {
      pushU32(1000 + i * 4);
      pushU64(10000 + i);
      pushU32(1);
      pushString(options.name ?? `mock-worker-${i}`);
      pushString(`/usr/bin/mock-worker-${i}`);
      pushString(`mock-worker-${i} --run`);
      pushString('sysmon');
      pushU8(1);
      pushString('mock/system');
    }
  } else {
    pushU64(0);
  }

  const dead = options.deadKeys ?? [];
  pushU64(dead.length);
  for (const dk of dead) {
    pushU32(dk.pid);
    pushU64(dk.ticks);
  }

  return new Uint8Array(chunks);
}

/** The app opens on an overview. Android has tabs for its pages, desktops a sidebar. */
export function openProcesses(): void {
  fireEvent.click(
    screen.queryByRole('tab', { name: 'Processes' }) ??
      screen.getByRole('button', { name: 'Processes' }),
  );
}
