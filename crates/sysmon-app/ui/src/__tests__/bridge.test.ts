import { invoke } from '@tauri-apps/api/core';
import { expect, it, vi } from 'vitest';
import { tauriBridge } from '../ipc/bridge';

vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {},
  invoke: vi.fn(() => Promise.resolve()),
}));

it('sends the start time of an action as a string, exact above 2^53', async () => {
  const windowsStartTime = 134_116_992_000_000_001n;
  await tauriBridge.dispatchProcessAction(1000, windowsStartTime, 'kill');
  expect(invoke).toHaveBeenCalledWith('dispatch_process_action', {
    pid: 1000,
    startTimeTicks: '134116992000000001',
    action: 'kill',
  });
});
