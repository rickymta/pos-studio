import { useEffect, useState } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { useApiControl } from '@/lib/api/hooks';
import { checkUpdate, installUpdate, onUpdateProgress, UPDATER_DISABLED } from '@/lib/native';
import type { UpdateInfo, UpdateProgress } from '@/lib/native';
import { vi } from '@/locales/vi';
import { formatBytes } from './backupModel';

const t = vi.update;

function message(e: unknown): string {
  if (e === UPDATER_DISABLED) return t.disabled;
  return typeof e === 'string' ? e : e instanceof Error ? e.message : vi.error.unknown;
}

/**
 * Cập nhật (V15, chỉ desktop): phiên bản hiện tại, "Kiểm tra cập nhật" (tự kiểm một lần khi mở);
 * có bản mới → ghi chú + "Cập nhật ngay" (máy chính: sẽ sao lưu, tắt máy chủ) + tiến độ tải.
 * Bản dựng chưa cấu hình → báo cài tay.
 */
export function UpdateSection() {
  const { mode } = useApiControl();
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(true);
  const [confirm, setConfirm] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function check() {
    setChecking(true);
    setError(null);
    try {
      setInfo(await checkUpdate());
    } catch (e) {
      setError(t.failed(message(e)));
    } finally {
      setChecking(false);
    }
  }

  // Tự kiểm một lần khi mở (tắt thì vỏ không gọi mạng).
  useEffect(() => {
    let live = true;
    checkUpdate()
      .then((i) => live && setInfo(i))
      .catch((e: unknown) => live && setError(t.failed(message(e))))
      .finally(() => live && setChecking(false));
    return () => {
      live = false;
    };
  }, []);

  async function install() {
    setConfirm(false);
    setInstalling(true);
    setError(null);
    setProgress(null);
    let unlisten: () => void = () => {};
    try {
      unlisten = await onUpdateProgress(setProgress);
      // Windows: trình cài chạy và ứng dụng thoát trong lệnh này.
      await installUpdate();
    } catch (e) {
      setError(t.installFailed(message(e)));
    } finally {
      unlisten();
      setInstalling(false);
    }
  }

  const available = info?.available ?? null;
  return (
    <div className="space-y-3">
      {info && info.current_version && <p>{t.current(info.current_version)}</p>}
      {info && !info.enabled && <p className="text-slate-600">{t.disabled}</p>}
      {info?.enabled && info.error && (
        <p role="alert" className="text-red-600">
          {t.failed(info.error)}
        </p>
      )}
      {info?.enabled && !info.error && !available && !checking && (
        <p className="text-green-700">{t.upToDate}</p>
      )}
      {available && (
        <div className="space-y-2 rounded border border-blue-200 bg-blue-50 p-3">
          <p className="font-medium">{t.available(available.version)}</p>
          {available.notes && <p className="whitespace-pre-line">{available.notes}</p>}
          {mode === 'main' && <p className="text-amber-800">{t.mainWarning}</p>}
          <button
            type="button"
            className={btnPrimary}
            disabled={installing}
            onClick={() => setConfirm(true)}
          >
            {t.installNow}
          </button>
        </div>
      )}
      {installing && (
        <div role="status" className="space-y-1">
          <p>
            {progress
              ? t.progress(
                  formatBytes(progress.downloaded),
                  progress.total ? formatBytes(progress.total) : null,
                )
              : t.downloading}
          </p>
          {progress?.total ? (
            <progress className="w-full" max={progress.total} value={progress.downloaded} />
          ) : null}
        </div>
      )}
      {error && (
        <p role="alert" className="text-red-600">
          {error}
        </p>
      )}
      {(!info || info.enabled) && (
        <button
          type="button"
          className={btnSecondary}
          disabled={checking || installing}
          onClick={() => void check()}
        >
          {checking ? t.checking : t.check}
        </button>
      )}
      <ConfirmDialog
        open={confirm}
        title={t.confirmTitle}
        body={mode === 'main' ? `${t.mainWarning} ${t.confirmBody}` : t.confirmBody}
        confirmLabel={t.installNow}
        onConfirm={() => void install()}
        onCancel={() => setConfirm(false)}
      />
    </div>
  );
}
