import { useState } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { Centered } from '@/features/connect/StatusScreens';
import { demoteToCounter, setMode } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import type { MainConflictCode } from './standbyModel';

const t = vi.superseded;

/**
 * Máy chính bị chặn vì máy chính khác của cùng cửa hàng (V12):
 * - `MAIN_SUPERSEDED`: đã có máy chính mới (máy dự phòng được nâng) → "Chuyển thành quầy phụ"
 *   (`demoteToCounter`, xác nhận): vỏ cất dữ liệu cũ, bỏ token, về màn chọn chế độ;
 * - `ANOTHER_MAIN_RUNNING`: máy kia cùng kỷ nguyên đang chạy → tắt máy đó rồi "Thử lại" (vỏ thử
 *   mở lại máy chủ), hoặc chuyển máy này thành quầy phụ của máy đó (`setMode('counter', url)`).
 *
 * `onDone`: đọc lại thông tin kết nối của vỏ.
 */
export function SupersededScreen({
  code,
  url,
  onDone,
}: {
  code: MainConflictCode;
  url: string | null | undefined;
  onDone: () => void;
}) {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const superseded = code === 'MAIN_SUPERSEDED';

  async function act(fn: () => Promise<unknown>, failed: (e: unknown) => string) {
    setConfirm(false);
    setBusy(true);
    setError(null);
    try {
      await fn();
      onDone();
    } catch (e) {
      setError(failed(e));
    } finally {
      setBusy(false);
    }
  }

  const demote = () =>
    act(
      async () => {
        await demoteToCounter();
        useSession.getState().clearDevice();
      },
      (e) => t.demoteFailed(typeof e === 'string' ? e : '?'),
    );
  const toCounter = () =>
    act(
      async () => {
        await setMode('counter', url ?? undefined);
        // Máy này chưa ghép nối với máy kia: về màn ghép nối.
        useSession.getState().clearDevice();
      },
      () => t.failed,
    );
  // Vỏ thử mở lại máy chủ nhúng (dò lại máy chính khác).
  const retry = () =>
    act(
      () => setMode('main'),
      () => t.failed,
    );

  return (
    <Centered>
      <div className="w-full max-w-lg space-y-4 rounded-lg bg-white p-5 text-left shadow sm:p-6">
        <h1 role="alert" className="text-lg font-semibold">
          {superseded ? t.title : t.anotherTitle}
        </h1>
        <p className="text-slate-600">
          {superseded ? t.body(url ?? null) : t.anotherBody(url ?? null)}
        </p>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          {superseded ? (
            <button
              type="button"
              className={`${btnPrimary} min-h-11`}
              disabled={busy}
              onClick={() => setConfirm(true)}
            >
              {t.demote}
            </button>
          ) : (
            <>
              {url && (
                <button
                  type="button"
                  className={`${btnSecondary} min-h-11`}
                  disabled={busy}
                  onClick={() => setConfirm(true)}
                >
                  {t.toCounter}
                </button>
              )}
              <button
                type="button"
                className={`${btnPrimary} min-h-11`}
                disabled={busy}
                onClick={() => void retry()}
              >
                {vi.common.retry}
              </button>
            </>
          )}
        </div>
      </div>
      <ConfirmDialog
        open={confirm}
        title={superseded ? t.demoteTitle : t.toCounterTitle}
        body={superseded ? t.demoteBody : t.toCounterBody}
        confirmLabel={superseded ? t.demote : t.toCounter}
        danger
        onConfirm={() => void (superseded ? demote() : toCounter())}
        onCancel={() => setConfirm(false)}
      />
    </Centered>
  );
}
