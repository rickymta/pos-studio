import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Field } from '@/components/Field';
import { btnPrimary, btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { ApiError, errorMessage, reasonMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { canPickFiles, pickFolder } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { BACKUPS_KEY, KEEP_MAX, KEEP_MIN, validateDailyAt } from './backupModel';
import type { BackupSettings } from './backupModel';

const t = vi.backup;

type FieldName = 'dir' | 'keep' | 'daily_at';

/**
 * Cài đặt sao lưu. Thư mục là đường dẫn **trên máy chính** nên chỉ sửa được trên máy chính
 * (`isMain`; desktop có "Chọn thư mục…", trình duyệt dev gõ đường dẫn); nơi khác chỉ xem.
 */
export function BackupSettingsForm({
  settings,
  dirEffective,
  isMain,
}: {
  settings: BackupSettings;
  dirEffective: string;
  isMain: boolean;
}) {
  const api = useApi();
  const qc = useQueryClient();
  const [enabled, setEnabled] = useState(settings.enabled);
  const [dir, setDir] = useState(settings.dir ?? '');
  const [keep, setKeep] = useState(String(settings.keep));
  const [dailyAt, setDailyAt] = useState(settings.daily_at);
  const [onShiftClose, setOnShiftClose] = useState(settings.on_shift_close);
  const [errors, setErrors] = useState<Partial<Record<FieldName, string>>>({});
  const [saving, setSaving] = useState(false);

  async function chooseFolder() {
    try {
      const picked = await pickFolder(t.pickFolderTitle);
      if (picked) setDir(picked);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  async function save() {
    const keepN = Number(keep);
    const local: Partial<Record<FieldName, string>> = {};
    if (!Number.isInteger(keepN) || keepN < KEEP_MIN || keepN > KEEP_MAX) {
      local.keep = t.invalidKeep;
    }
    if (!validateDailyAt(dailyAt)) local.daily_at = t.invalidDailyAt;
    setErrors(local);
    if (Object.keys(local).length > 0) return;
    setSaving(true);
    try {
      const body: BackupSettings = {
        enabled,
        // Thiết bị khác máy chính gửi lại nguyên thư mục cũ (đổi thư mục chỉ trên máy chính).
        dir: isMain ? dir.trim() || null : (settings.dir ?? null),
        keep: keepN,
        daily_at: dailyAt,
        on_shift_close: onShiftClose,
      };
      await api.put<BackupSettings>('/api/v1/backups/settings', body);
      toast.success(t.saved);
      void qc.invalidateQueries({ queryKey: BACKUPS_KEY });
    } catch (e) {
      const field = (
        e instanceof ApiError && e.code === 'VALIDATION_FAILED'
          ? (e.details as { field?: unknown } | undefined)?.field
          : undefined
      ) as FieldName | undefined;
      if (field === 'dir' || field === 'keep' || field === 'daily_at') {
        setErrors({ [field]: reasonMessage(e) });
      } else {
        toast.error(reasonMessage(e));
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="space-y-3">
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
        {t.enabled}
      </label>
      {isMain ? (
        <Field label={t.dir} error={errors.dir} hint={`${t.dirEffective}: ${dirEffective}`}>
          <div className="flex gap-2">
            <input
              className={`${inputCls} ${errors.dir ? inputErrCls : ''}`}
              value={dir}
              placeholder={t.dirPlaceholder}
              onChange={(e) => setDir(e.target.value)}
            />
            {canPickFiles() && (
              <button
                type="button"
                className={`${btnSecondary} shrink-0`}
                onClick={() => void chooseFolder()}
              >
                {t.pickFolder}
              </button>
            )}
          </div>
        </Field>
      ) : (
        <div>
          <div className="mb-1 text-slate-600">{t.dir}</div>
          <div className="break-all">{settings.dir || t.dirDefault}</div>
          <div className="mt-1 text-slate-400">{t.dirMainOnly}</div>
        </div>
      )}
      <div className="grid grid-cols-2 gap-3">
        <Field label={t.keep} error={errors.keep}>
          <input
            className={`${inputCls} ${errors.keep ? inputErrCls : ''}`}
            inputMode="numeric"
            value={keep}
            onChange={(e) => setKeep(e.target.value)}
          />
        </Field>
        <Field label={t.dailyAt} error={errors.daily_at}>
          <input
            className={`${inputCls} ${errors.daily_at ? inputErrCls : ''}`}
            placeholder="22:00"
            value={dailyAt}
            onChange={(e) => setDailyAt(e.target.value)}
          />
        </Field>
      </div>
      <label className="flex items-center gap-2">
        <input
          type="checkbox"
          checked={onShiftClose}
          onChange={(e) => setOnShiftClose(e.target.checked)}
        />
        {t.onShiftClose}
      </label>
      <button type="button" className={btnPrimary} disabled={saving} onClick={() => void save()}>
        {vi.common.save}
      </button>
    </div>
  );
}
