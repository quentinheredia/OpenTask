/** What the desktop shell offers beside telemetry: saving files and the HUD window. */
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { tauriBridge } from './bridge';

const HUD_LABEL = 'hud';
const HUD_HASH = '#hud';

export function isHudWindow(): boolean {
  return tauriBridge.isTauriRuntime()
    ? getCurrentWindow().label === HUD_LABEL
    : window.location.hash === HUD_HASH;
}

/** Saves to the Downloads folder, and answers with where. */
export async function saveExport(fileName: string, contents: string): Promise<string> {
  if (tauriBridge.isTauriRuntime()) {
    return invoke<string>('save_export', { fileName, contents });
  }
  const url = URL.createObjectURL(new Blob([contents], { type: 'text/plain;charset=utf-8' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = fileName;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  return fileName;
}

export async function openHud(): Promise<void> {
  if (tauriBridge.isTauriRuntime()) {
    return invoke('open_hud');
  }
  window.open(HUD_HASH, 'sysmon-hud', 'popup,width=432,height=498');
}

export async function closeHud(): Promise<void> {
  if (tauriBridge.isTauriRuntime()) {
    return invoke('close_hud');
  }
  window.close();
}

export async function setHudPinned(pinned: boolean): Promise<void> {
  if (tauriBridge.isTauriRuntime()) {
    await invoke('set_hud_pinned', { pinned });
  }
}

export async function showMain(): Promise<void> {
  if (tauriBridge.isTauriRuntime()) {
    return invoke('show_main');
  }
  (window.opener as Window | null)?.focus();
}
