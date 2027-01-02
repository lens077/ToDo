import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/**
 * 桌面阅读库 ↔ todo-sync 服务器的自动对账（决策⑩：凭据 = 账号令牌）。
 *
 * 前端把凭据交给 Rust 的常驻线程：它保持 `/stream` 长连接，连上就先跑一次
 * 全量对账（离线期间写入的条目在这一步补推），之后每个 change 事件触发一次；
 * 断开则按 5s→60s 退避重试。手工 token 配置（virgo-sync-config）已退役。
 */
export interface SyncConfig {
  base: string;
  token: string;
}

export interface SyncReport {
  pulled: number;
  pushed: number;
  /** 已有一轮同步在跑，本轮直接跳过。 */
  skipped: boolean;
  /** 本轮在完成前被取消。 */
  cancelled: boolean;
  errors: string[];
  /** Server-requested backoff, in seconds; absent in older clients/servers. */
  retry_after_secs?: number | null;
  auth_rejected?: boolean;
}

export interface SyncProgress {
  stage: 'reconcile' | 'push' | 'pull' | 'done';
  done: number;
  total: number;
  label: string;
}

export type LinkState = 'idle' | 'connecting' | 'online' | 'offline';

export interface LinkStatus {
  state: LinkState;
  retry_in: number;
  error: string | null;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** 交给 Rust 常驻线程；重复调用会以新配置重启连接。 */
export async function startSyncWatcher(config: SyncConfig): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('reading_sync_watch_start', { base: config.base.trim(), token: config.token.trim() });
}

export async function stopSyncWatcher(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('reading_sync_watch_stop');
}

/** 取消正在进行的同步：当前这一篇处理完后停下，已完成的保留。 */
export async function cancelSync(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke('reading_sync_cancel');
}

export interface SyncEventHandlers {
  onLink?: (status: LinkStatus) => void;
  onStart?: () => void;
  onProgress?: (progress: SyncProgress) => void;
  onSynced?: (report: SyncReport) => void;
  onError?: (message: string) => void;
}

/** 订阅自动对账事件。返回取消订阅的函数。 */
export async function onSyncEvents(handlers: SyncEventHandlers): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  const unlisten = await Promise.all([
    handlers.onLink ? listen<LinkStatus>('reading://link', (event) => handlers.onLink?.(event.payload)) : null,
    handlers.onStart ? listen('reading://sync-start', () => handlers.onStart?.()) : null,
    handlers.onProgress
      ? listen<SyncProgress>('reading://sync-progress', (event) => handlers.onProgress?.(event.payload))
      : null,
    handlers.onSynced ? listen<SyncReport>('reading://synced', (event) => handlers.onSynced?.(event.payload)) : null,
    handlers.onError ? listen<string>('reading://sync-error', (event) => handlers.onError?.(event.payload)) : null,
  ]);
  return () => unlisten.forEach((stop) => stop?.());
}
