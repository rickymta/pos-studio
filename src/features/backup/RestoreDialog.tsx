import { useState } from 'react';
import { Modal } from '@/components/Modal';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { canPickFiles, pickBackupFile } from '@/lib/native';
import { toast } from '@/lib/toast';
import { formatDateTime } from '@/lib/format';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { backupKindLabel } from './backupModel';
import type { Backup } from './backupModel';

type RestoreReport = components['schemas']['RestoreReportDto'];
const t = vi.backup.restoreDialog;

/** Khôi phục một gói trong danh sách, hoặc một file `.posbak` bất kỳ trên máy chính. */
export type RestoreSource = { kind: 'list'; backup: Backup } | { kind: 'file' };

type Step = 'info' | 'confirm' | 'running';

/**
 * Khôi phục (V5, chỉ trên máy chính): bước 1 xem thông tin gói và cảnh báo; bước 2 gõ
 * `KHÔI PHỤC` → `POST /backups/restore` (`file_name` hoặc `path`) → máy chính ngắt mọi thiết bị và
 * xoá mọi phiên → về màn đăng nhập.
 */
export function RestoreDialog({ source, onClose }: { source: RestoreSource; onClose: () => void }) {
  const api = useApi();
  const [step, setStep] = useState<Step>('info');
  const [path, setPath] = useState('');
  const [word, setWord] = useState('');
  const [error, setError] = useState<string | null>(null);

  const backup = source.kind === 'list' ? source.backup : null;
  const ready = source.kind === 'list' || path.trim() !== '';

  async function chooseFile() {
    try {
      const picked = await pickBackupFile();
      if (picked) setPath(picked);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function run() {
    setStep('running');
    setError(null);
    try {
      const body = backup ? { file_name: backup.file_name } : { path: path.trim() };
      await api.post<RestoreReport>('/api/v1/backups/restore', body);
      toast.success(t.done);
      onClose();
      // Máy chính đã xoá mọi phiên: đăng nhập lại.
      useSession.getState().clearSession();
    } catch (e) {
      setError(reasonMessage(e));
      setStep('confirm');
    }
  }

  const footer =
    step === 'info' ? (
      <>
        <button type="button" className={btnSecondary} onClick={onClose}>
          {vi.common.cancel}
        </button>
        <button
          type="button"
          className={btnPrimary}
          disabled={!ready}
          onClick={() => {
            setError(null);
            setStep('confirm');
          }}
        >
          {t.next}
        </button>
      </>
    ) : step === 'confirm' ? (
      <>
        <button type="button" className={btnSecondary} onClick={() => setStep('info')}>
          {t.back}
        </button>
        <button
          type="button"
          className="rounded bg-red-600 px-4 py-1.5 font-medium text-white hover:bg-red-700 disabled:opacity-50"
          disabled={word.trim() !== t.confirmWord}
          onClick={() => void run()}
        >
          {t.submit}
        </button>
      </>
    ) : null;

  return (
    <Modal
      open
      title={t.title}
      // Đang khôi phục thì không cho đóng (kết quả phải được xử lý).
      onClose={() => step !== 'running' && onClose()}
      footer={footer}
    >
      <div className="space-y-3">
        {step === 'info' && (
          <>
            {backup ? (
              <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
                <dt className="text-slate-500">{t.file}</dt>
                <dd className="break-all">{backup.file_name}</dd>
                <dt className="text-slate-500">{t.store}</dt>
                <dd>{backup.store_name ?? '—'}</dd>
                <dt className="text-slate-500">{t.createdAt}</dt>
                <dd>
                  {backup.created_at ? formatDateTime(backup.created_at) : '—'} (
                  {backupKindLabel(backup.kind)})
                </dd>
                <dt className="text-slate-500">{t.schema}</dt>
                <dd>{backup.schema_version ?? '—'}</dd>
                <dt className="text-slate-500">{t.images}</dt>
                <dd>{backup.images_included ? vi.backup.withImages : vi.backup.sharedImages}</dd>
              </dl>
            ) : (
              <>
                <label className="block">
                  <span className="mb-1 block text-slate-600">{t.path}</span>
                  <div className="flex gap-2">
                    <input
                      className={inputCls}
                      value={path}
                      onChange={(e) => setPath(e.target.value)}
                    />
                    {canPickFiles() && (
                      <button
                        type="button"
                        className={`${btnSecondary} shrink-0`}
                        onClick={() => void chooseFile()}
                      >
                        {t.chooseFile}
                      </button>
                    )}
                  </div>
                </label>
                <p className="text-slate-500">{t.fromFileNote}</p>
              </>
            )}
            <p role="note" className="rounded bg-amber-50 p-3 text-amber-800">
              {t.warning}
            </p>
          </>
        )}
        {step === 'confirm' && (
          <>
            {!backup && <p className="break-all">{path.trim()}</p>}
            <p className="rounded bg-amber-50 p-3 text-amber-800">{t.warning}</p>
            <label className="block">
              <span className="mb-1 block text-slate-600">{t.typeToConfirm(t.confirmWord)}</span>
              <input
                className={inputCls}
                value={word}
                autoComplete="off"
                onChange={(e) => setWord(e.target.value)}
              />
            </label>
          </>
        )}
        {step === 'running' && <p role="status">{t.running}</p>}
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
      </div>
    </Modal>
  );
}
