import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { useApiControl } from '@/lib/api/hooks';
import { backoffDelay } from '@/lib/api/events';
import { useStandbyLocal } from '@/features/standby/standbyModel';
import { PromoteButton } from '@/features/standby/StandbySection';
import { canDiscover, canStandby, rediscoverServer } from '@/lib/native';
import { vi } from '@/locales/vi';
import { ChangeAddressButton } from './ChangeAddressDialog';
import { changeServer } from './changeServer';

export function Centered({ children }: { children: ReactNode }) {
  return (
    <div className="flex h-full min-h-screen items-center justify-center p-4 text-center sm:p-8">
      {children}
    </div>
  );
}

function Panel({ children }: { children: ReactNode }) {
  return (
    <Centered>
      <div className="w-full max-w-lg space-y-4 rounded-lg bg-white p-5 text-left shadow sm:p-6">
        {children}
      </div>
    </Centered>
  );
}

/** "Đổi máy chính" (quên máy chính hiện tại, về màn chọn chế độ). */
export function ChangeServerButton({
  className = `${btnSecondary} min-h-11`,
}: {
  className?: string;
}) {
  const control = useApiControl();
  const [error, setError] = useState(false);
  return (
    <>
      <button
        type="button"
        className={className}
        onClick={() => {
          setError(false);
          changeServer(control.refreshConnection).catch(() => setError(true));
        }}
      >
        {vi.connect.changeServer}
      </button>
      {error && (
        <p role="alert" className="text-red-600">
          {vi.error.unknown}
        </p>
      )}
    </>
  );
}

/**
 * "Tìm lại máy chính" của quầy phụ desktop (N12): máy chính cùng cửa hàng ở địa chỉ khác (và
 * chứng minh được token, vỏ kiểm) → đọc lại kết nối; không thấy → báo và `onRetry`.
 */
function useRediscover(url: string, onRetry: () => void) {
  const control = useApiControl();
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function run() {
    setBusy(true);
    setMsg(null);
    try {
      const c = await rediscoverServer();
      if (c.base_url && c.base_url !== url) {
        control.refreshConnection();
        return;
      }
      setMsg(vi.connect.rediscoverFailed);
      onRetry();
    } catch {
      setMsg(vi.connect.rediscoverFailed);
    } finally {
      setBusy(false);
    }
  }
  return { msg, busy, run };
}

/**
 * Quầy phụ không gọi được `/health` của máy chính: tự thử lại theo backoff (N9), nút "Thử lại",
 * ứng dụng desktop có thêm "Tìm lại máy chính" (N12). Không có nút quên máy chính (N16). Thiết bị
 * khách có "Đổi địa chỉ máy chính (giữ ghép nối)" (V20); quầy dự phòng có bản sao có "Nâng làm
 * máy chính" (máy chính đã chết thì không đăng nhập được, V11).
 */
export function UnreachableScreen({ url, onRetry }: { url: string; onRetry: () => void }) {
  const control = useApiControl();
  const retryRef = useRef(onRetry);
  useEffect(() => {
    retryRef.current = onRetry;
  }, [onRetry]);
  const [attempt, setAttempt] = useState(0);
  const [secs, setSecs] = useState<number | null>(null);
  const rediscover = useRediscover(url, onRetry);
  const standby = control.mode === 'counter' && canStandby();
  const local = useStandbyLocal(standby);

  useEffect(() => {
    const at = Date.now() + backoffDelay(attempt);
    const tick = () => setSecs(Math.max(0, Math.ceil((at - Date.now()) / 1000)));
    const interval = setInterval(tick, 250);
    const timer = setTimeout(() => {
      retryRef.current();
      setAttempt((a) => a + 1);
    }, at - Date.now());
    return () => {
      clearInterval(interval);
      clearTimeout(timer);
    };
  }, [attempt]);

  return (
    <Panel>
      <h1 role="alert" className="text-lg font-semibold">
        {vi.connect.unreachableTitle(url)}
      </h1>
      <p className="text-slate-600">{vi.connect.unreachableHint}</p>
      {secs !== null && <p className="text-slate-500">{vi.connect.retryIn(secs)}</p>}
      {rediscover.msg && <p className="text-amber-700">{rediscover.msg}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        {standby && <PromoteButton info={local.data} className={`${btnSecondary} min-h-11`} />}
        <ChangeAddressButton className={`${btnSecondary} min-h-11`} />
        {canDiscover() && (
          <button
            type="button"
            className={`${btnSecondary} min-h-11`}
            disabled={rediscover.busy}
            onClick={() => void rediscover.run()}
          >
            {vi.connect.rediscover}
          </button>
        )}
        <button
          type="button"
          className={`${btnPrimary} min-h-11`}
          onClick={() => {
            onRetry();
            setAttempt(0);
          }}
        >
          {vi.common.retry}
        </button>
      </div>
    </Panel>
  );
}

/** Địa chỉ đang lưu là máy chính của cửa hàng khác với token của quầy này. */
export function StoreMismatchScreen({ storeName }: { storeName?: string | null }) {
  return (
    <Panel>
      <h1 role="alert" className="text-lg font-semibold">
        {vi.connect.otherStore(storeName || vi.connect.unknownStore)}
      </h1>
      <p className="text-slate-600">{vi.connect.otherStoreHint}</p>
      <div className="flex justify-end">
        <ChangeServerButton className={`${btnPrimary} min-h-11`} />
      </div>
    </Panel>
  );
}

/** Quầy phụ nối tới máy chính chưa thiết lập (thiết lập chỉ làm được trên chính máy chính). */
export function NotSetUpScreen({ onRetry }: { onRetry: () => void }) {
  return (
    <Panel>
      <h1 role="alert" className="text-lg font-semibold">
        {vi.connect.notSetUp}
      </h1>
      <p className="text-slate-600">{vi.connect.notSetUpHint}</p>
      <div className="flex flex-wrap justify-end gap-2">
        <ChangeServerButton />
        <button type="button" className={`${btnPrimary} min-h-11`} onClick={onRetry}>
          {vi.common.retry}
        </button>
      </div>
    </Panel>
  );
}

/**
 * Địa chỉ đang lưu là máy chính cũ (V12): `/health` báo đã bị thay, hoặc kỷ nguyên thấp hơn kỷ
 * nguyên đã thấy. Không nói chuyện tiếp với máy đó: quầy phụ desktop tự tìm lại máy chính mới một
 * lần; còn có "Đổi địa chỉ máy chính (giữ ghép nối)" và "Thử lại".
 */
export function StaleServerScreen({ url, onRetry }: { url: string; onRetry: () => void }) {
  const rediscover = useRediscover(url, onRetry);
  const run = useRef(rediscover.run);
  const auto = canDiscover();
  useEffect(() => {
    if (auto) void run.current();
  }, [auto]);
  return (
    <Panel>
      <h1 role="alert" className="text-lg font-semibold">
        {vi.connect.staleTitle}
      </h1>
      <p className="text-slate-600">{vi.connect.staleHint}</p>
      <p className="break-all text-slate-500">{url}</p>
      {rediscover.msg && <p className="text-amber-700">{rediscover.msg}</p>}
      <div className="flex flex-wrap justify-end gap-2">
        <ChangeAddressButton className={`${btnSecondary} min-h-11`} />
        {auto && (
          <button
            type="button"
            className={`${btnSecondary} min-h-11`}
            disabled={rediscover.busy}
            onClick={() => void rediscover.run()}
          >
            {vi.connect.rediscover}
          </button>
        )}
        <button type="button" className={`${btnPrimary} min-h-11`} onClick={onRetry}>
          {vi.common.retry}
        </button>
      </div>
    </Panel>
  );
}
