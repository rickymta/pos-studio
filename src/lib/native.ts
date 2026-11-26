import { invoke, isTauri } from '@tauri-apps/api/core';

export type DeviceMode = 'main' | 'counter' | 'mobile';

export interface ConnectionInfo {
  mode: DeviceMode | null;
  base_url: string | null;
  app_version: string;
  /** `PORT_IN_USE` hoặc `SERVER_START_FAILED` khi máy chủ nhúng không chạy được. */
  error?: string | null;
}

function browserFallback(): ConnectionInfo {
  return {
    mode: 'main',
    base_url: import.meta.env.VITE_API_URL ?? 'http://127.0.0.1:47615',
    app_version: 'dev',
  };
}

export function getConnection(): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserFallback());
  return invoke<ConnectionInfo>('get_connection');
}

/** Từ chối với `"INVALID_SERVER_URL"` nếu địa chỉ máy chính không hợp lệ. */
export function setMode(mode: DeviceMode, serverUrl?: string): Promise<ConnectionInfo> {
  if (!isTauri()) return Promise.resolve(browserFallback());
  return invoke<ConnectionInfo>('set_mode', { mode, serverUrl });
}
