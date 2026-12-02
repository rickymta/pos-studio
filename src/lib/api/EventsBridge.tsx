import { useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import {
  canDiscover,
  canStandby,
  isClientMode,
  rediscoverServer,
  standbyRefresh,
} from '@/lib/native';
import { useConnection } from '@/stores/connection';
import { useSession } from '@/stores/session';
import { APP_VERSION } from './client';
import { keysForEvent } from './eventMap';
import { createEventStream, wsUrl } from './events';
import { useApiControl, useBaseUrl } from './hooks';
import { invalidateAll, invalidateKey } from './invalidate';

/** Gộp các key nhận trong khoảng này thành một lượt làm mới (N22). */
export const FLUSH_MS = 150;
/** Quầy phụ (Tauri): sau từng này lần nối hỏng liên tiếp thì tìm lại máy chính một lần (N12). */
const REDISCOVER_AFTER = 3;

/**
 * Nối kênh sự kiện của máy chính khi đã đăng nhập (gắn trong phần đã đăng nhập, `key` theo
 * phiên): làm mới cache theo sự kiện, cập nhật trạng thái kết nối, xử lý thu hồi / hết phiên /
 * khác phiên bản. Không bỏ sự kiện do chính thiết bị này gây ra (N22).
 */
export function EventsBridge({ WebSocketImpl }: { WebSocketImpl?: typeof WebSocket }) {
  const baseUrl = useBaseUrl();
  const qc = useQueryClient();
  const control = useApiControl();

  useEffect(() => {
    const start = useSession.getState();
    if (!start.deviceToken || !start.sessionToken) return;

    const pending = new Set<string>();
    let all = false;
    let flushTimer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      flushTimer = undefined;
      if (all) invalidateAll(qc);
      else for (const k of pending) invalidateKey(qc, k);
      pending.clear();
      all = false;
    };
    const queue = (keys: 'all' | string[]) => {
      if (keys === 'all') all = true;
      else keys.forEach((k) => pending.add(k));
      if (!all && pending.size === 0) return;
      flushTimer ??= setTimeout(flush, FLUSH_MS);
    };

    const rediscover = control.mode === 'counter' && canDiscover();
    let rediscovered = false;
    // Quầy phụ của ứng dụng desktop chạy `Replicator` (máy dự phòng, V9).
    const standbyShell = control.mode === 'counter' && canStandby();

    /**
     * Máy chính này đã bị thay (WS 4410): thiết bị khách coi như mất máy chính và tìm máy chính
     * mới; máy chính (chính nó bị thay) đọc lại kết nối để hiện màn "bị thay".
     */
    const superseded = () => {
      if (!isClientMode(control.mode)) {
        control.refreshConnection();
        void qc.invalidateQueries({ queryKey: ['health'] });
        return;
      }
      void rediscoverServer()
        .then((c) => {
          if (c.base_url && c.base_url !== baseUrl) control.refreshConnection();
          else void qc.invalidateQueries({ queryKey: ['health'] });
        })
        .catch(() => void qc.invalidateQueries({ queryKey: ['health'] }));
    };

    const stream = createEventStream({
      url: wsUrl(baseUrl),
      WebSocketImpl,
      hello: () => {
        const s = useSession.getState();
        return {
          type: 'hello',
          device_token: s.deviceToken ?? '',
          session_token: s.sessionToken ?? '',
          app_version: APP_VERSION,
        };
      },
      onEvent: (e) => {
        switch (e.kind) {
          case 'session.revoked':
            useSession.getState().clearSession();
            return;
          case 'device.revoked':
            control.deviceRevoked();
            return;
          case 'server.shutdown':
            // Trạng thái "máy chính tắt" đến từ mã đóng 1001 ngay sau đó.
            return;
          case 'settings.changed':
            // Vừa được chỉ định / bỏ chỉ định máy dự phòng: vỏ nối lại ngay thay vì chờ.
            if (standbyShell && e.ids?.includes('standby')) void standbyRefresh().catch(() => {});
            break;
        }
        queue(keysForEvent(e));
      },
      onStatus: (status, info) => {
        useConnection.getState().setStatus(status, info);
        if (status === 'online') rediscovered = false;
        if (
          rediscover &&
          status === 'offline' &&
          info.attempt >= REDISCOVER_AFTER &&
          !rediscovered
        ) {
          rediscovered = true;
          void rediscoverServer()
            .then((c) => {
              if (c.base_url && c.base_url !== baseUrl) control.refreshConnection();
            })
            .catch(() => {});
        }
      },
      onClose4401: () => useSession.getState().clearSession(),
      onClose4403: () => control.deviceRevoked(),
      onClose4404: () => control.deviceUnknown(),
      onIncompatible: (d) => control.reportIncompatible(d),
      onClose4410: superseded,
    });
    useConnection.getState().setRetry(stream.retryNow);

    return () => {
      stream.stop();
      clearTimeout(flushTimer);
      useConnection.getState().reset();
    };
  }, [baseUrl, qc, control, WebSocketImpl]);

  return null;
}
