import { btnSecondary } from '@/components/styles';
import { formatDateTime } from '@/lib/format';
import { vi } from '@/locales/vi';
import { backupKindLabel, formatBytes } from './backupModel';
import type { Backup } from './backupModel';

const t = vi.backup;

/** Danh sách gói sao lưu (mới nhất trước). `onRestore` chỉ truyền trên máy chính. */
export function BackupList({
  items,
  onRestore,
}: {
  items: Backup[];
  onRestore?: (b: Backup) => void;
}) {
  if (items.length === 0) return <p className="text-slate-500">{t.none}</p>;
  return (
    <table className="w-full text-left">
      <thead className="text-slate-500">
        <tr>
          <th className="py-1 pr-3 font-normal">{t.cols.time}</th>
          <th className="py-1 pr-3 font-normal">{t.cols.kind}</th>
          <th className="py-1 pr-3 text-right font-normal">{t.cols.size}</th>
          <th className="py-1 pr-3 font-normal">{t.cols.images}</th>
          {onRestore && <th className="py-1" />}
        </tr>
      </thead>
      <tbody>
        {items.map((b) => (
          <tr key={b.file_name} className="border-t border-slate-100 align-top">
            <td className="py-1.5 pr-3">
              <div>{b.created_at ? formatDateTime(b.created_at) : '—'}</div>
              <div className="text-xs break-all text-slate-400">{b.file_name}</div>
            </td>
            <td className="py-1.5 pr-3">
              {b.error ? (
                <span className="text-red-600">{t.broken(b.error)}</span>
              ) : (
                backupKindLabel(b.kind)
              )}
            </td>
            <td className="py-1.5 pr-3 text-right whitespace-nowrap">
              {formatBytes(b.size_bytes)}
            </td>
            <td className="py-1.5 pr-3">{b.images_included ? t.withImages : t.sharedImages}</td>
            {onRestore && (
              <td className="py-1.5 text-right">
                {!b.error && (
                  <button
                    type="button"
                    className={btnSecondary}
                    aria-label={`${t.restore} ${b.file_name}`}
                    onClick={() => onRestore(b)}
                  >
                    {t.restore}
                  </button>
                )}
              </td>
            )}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
